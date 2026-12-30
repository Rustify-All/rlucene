/*
 * Licensed to the Apache Software Foundation (ASF) under one or more
 * contributor license agreements.  See the NOTICE file distributed with
 * this work for additional information regarding copyright ownership.
 * The ASF licenses this file to You under the Apache License, Version 2.0
 * (the "License"); you may not use this file except in compliance with
 * the License.  You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
use crate::core::index::index_reader::{CacheHelper, CacheKey, IndexReader};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::search::doc_id_set::DocIdSet;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{IntoQuery, Query, QueryBase};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::Weight;
use crate::core::util::TryIntoInt;
use crate::core::util::bit_doc_id_set::BitDocIdSet;
use crate::core::util::bit_set::{self, SparseFixedBitSetBitSet};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::bit_set_producer::BitSetProducer;
use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};
use std::collections::HashMap;
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A [`BitSetProducer`] that wraps a query and caches matching bit sets per segment.
#[derive(Clone)]
pub struct QueryBitSetProducer {
  query: Query,
  pub(crate) cache: Arc<Cache>,
}

impl QueryBitSetProducer {
  /// Wraps another query's result and caches it into bit sets.
  pub fn new<Q: IntoQuery>(query: Q) -> Self {
    Self {
      query: query.into_query(),
      cache: Arc::default(),
    }
  }

  /// Gets the contained query.
  pub fn get_query(&self) -> &Query {
    &self.query
  }
}

impl BitSetProducer for QueryBitSetProducer {
  type BitSet = Arc<SparseFixedBitSetBitSet>;

  fn get_bit_set<IRC, SIM>(
    &self,
    context: &LeafReaderContext<IRC::LeafReader>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BitSet>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let reader = context.reader();
    let cache_helper = reader.get_core_cache_helper()?;

    let mut doc_id_set = None;
    if let Some(cache_helper) = &cache_helper {
      doc_id_set = self.cache.get(&cache_helper.get_key());
    }
    let mut uncached = None;
    if doc_id_set.is_none() {
      let top_level_context = searcher.get_top_reader_context();
      if &ReaderUtil::get_top_level_context(context).id != top_level_context.base().id() {
        return Err(LuceneError::illegal_argument(
          "Leaf does not belong to the top-level context",
        ));
      }
      let rewritten = searcher.rewrite(self.query.clone())?;
      // Bypass the searcher's query cache for this weight without changing the caller's settings.
      let weight = rewritten.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
      let scorer = weight.scorer(context, searcher)?;

      let set = match scorer {
        None => None, // Cache the absence of a scorer as an empty result.
        Some(mut scorer) => {
          let bits = bit_set::of(&mut scorer, reader.max_doc()?.try_convert()?)?;
          Some(BitDocIdSet::new(Some(bits))?)
        },
      };
      if let Some(cache_helper) = cache_helper {
        doc_id_set = Some(self.cache.put(&cache_helper, set)?);
      } else {
        uncached = set;
      }
    }
    let doc_id_set = doc_id_set.as_deref().unwrap_or(&uncached);
    Ok(doc_id_set.as_ref().and_then(DocIdSet::bits))
  }
}

impl fmt::Debug for QueryBitSetProducer {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.debug_struct("QueryBitSetProducer")
      .field("query", &self.query)
      .finish_non_exhaustive()
  }
}

impl Display for QueryBitSetProducer {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "QueryBitSetProducer({})",
      self.query.to_string("").map_err(|_| fmt::Error)?
    )
  }
}

impl PartialEq for QueryBitSetProducer {
  fn eq(&self, other: &Self) -> bool {
    self.query == other.query
  }
}

impl Eq for QueryBitSetProducer {}

impl Hash for QueryBitSetProducer {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.query.hash(state);
  }
}

// An entry containing None is a cached empty result. A missing key requires a search.
type CachedDocIdSet = Option<BitDocIdSet<SparseFixedBitSetBitSet>>;

// Keys are stored by value. The core's close listener holds a weak reference to
// the cache and evicts the entry when the last reader sharing that core closes.
#[derive(Default)]
pub(crate) struct Cache {
  entries: Mutex<HashMap<CacheKey, CachedDocIdSet>>,
}

impl Cache {
  fn get(&self, key: &CacheKey) -> Option<MappedMutexGuard<'_, CachedDocIdSet>> {
    MutexGuard::try_map(self.entries.lock(), |entries| entries.get_mut(key)).ok()
  }

  fn put<H: CacheHelper>(
    self: &Arc<Self>,
    helper: &H,
    doc_id_set: CachedDocIdSet,
  ) -> Result<MappedMutexGuard<'_, CachedDocIdSet>> {
    let key = helper.get_key();
    let entries = self.entries.lock();
    if !entries.contains_key(&key) {
      let weak = Arc::downgrade(self);
      helper.add_closed_listener(Arc::new(move |key: &CacheKey| {
        if let Some(cache) = weak.upgrade() {
          cache.entries.lock().remove(key);
        }
        Ok(())
      }))?;
    }
    Ok(MutexGuard::map(entries, |entries| {
      entries.entry(key).insert_entry(doc_id_set).into_mut()
    }))
  }

  #[cfg(test)]
  pub(crate) fn len(&self) -> usize {
    self.entries.lock().len()
  }
}
