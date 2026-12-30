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
use crate::core::index::byte_vector_values::{ByteVectorValues, check_field};
use crate::core::index::field_info::FieldInfo;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::query_timeout::QueryTimeout;
use crate::core::search::abstract_knn_vector_query::{
  AbstractKnnVectorQuery, AbstractKnnVectorQueryBase, NO_RESULTS,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::knn_byte_vector_query::KnnByteVectorQuery;
use crate::core::search::knn_collector::{KnnCollector, KnnCollectorEnum};
use crate::core::search::query::{Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::time_limiting_knn_collector_manager::TimeLimitingKnnCollectorManager;
use crate::core::search::top_docs::TopDocs;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_set::{BitSet, BitSetEnum2};
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::diversifying_children_float_knn_vector_query::DiversifyingChildrenVectorScorer;
use crate::join::diversifying_nearest_children_knn_collector_manager::{
  DiversifyingNearestChildrenKnnCollectorManager, KnnCollectorVisitor,
};
use crate::join::{BitSetProducer, QueryBitSetProducer};
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

/// Searches byte vectors for the top `k` children, keeping at most one hit per parent.
/// Rewriting executes the vector search and produces child document IDs and scores.
/// To score their parents, pass the rewritten query and the same parent filter to
/// [`ToParentBlockJoinQuery`](crate::join::ToParentBlockJoinQuery) with
/// [`Max`](crate::join::ScoreMode::Max).
#[derive(Clone, Debug)]
pub struct DiversifyingChildrenByteKnnVectorQuery {
  base: KnnByteVectorQuery,
  parents_filter: Option<Box<QueryBitSetProducer>>,
}

impl DiversifyingChildrenByteKnnVectorQuery {
  /// Searches `field` for vectors nearest to `query`. The optional `child_filter` limits
  /// eligible children. Supply `parents_filter` to identify the end of each block.
  pub fn new<T, V>(
    field: T,
    query: V,
    child_filter: Option<Query>,
    k: usize,
    parents_filter: Option<QueryBitSetProducer>,
  ) -> Result<Self>
  where
    T: Into<String>,
    V: Into<Vec<u8>>,
  {
    let base = KnnByteVectorQuery::with_filter(field, query, k, child_filter)?;
    Ok(Self {
      base,
      parents_filter: parents_filter.map(Box::new),
    })
  }

  pub fn get_target_copy(&self) -> Vec<u8> {
    self.base.get_target_copy()
  }
}

impl AbstractKnnVectorQuery for DiversifyingChildrenByteKnnVectorQuery {
  fn base(&self) -> &AbstractKnnVectorQueryBase {
    self.base.base()
  }

  fn exact_search<IRC, SIM, T, Q>(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    accept_iterator: BitSetIterator<T>,
    query_timeout: Option<&Q>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<TopDocs<ScoreDoc>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    T: BitSet,
    Q: QueryTimeout,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let field = &self.base().field;
    let Some(vector_values) = context.reader().get_byte_vector_values(field)? else {
      check_field(context.reader(), field)?;
      return Ok(NO_RESULTS.clone());
    };

    let parents_filter = self
      .parents_filter
      .as_deref()
      .ok_or_else(|| LuceneError::illegal_state("parentsFilter is null"))?;
    let Some(parent_bit_set) = parents_filter.get_bit_set(context, searcher)? else {
      return Ok(NO_RESULTS.clone());
    };
    let Some(scorer) = vector_values.scorer(self.base.target())? else {
      return Ok(NO_RESULTS.clone());
    };

    // The shared exact search handles timeout reporting and removes unused
    // heap entries for both byte and float vectors.
    match parent_bit_set.as_ref() {
      BitSetEnum2::A(bits) => DiversifyingChildrenVectorScorer::new(accept_iterator, bits, scorer)
        .top_docs(self.base().k, query_timeout),
      BitSetEnum2::B(bits) => DiversifyingChildrenVectorScorer::new(accept_iterator, bits, scorer)
        .top_docs(self.base().k, query_timeout),
    }
  }

  type KnnCollectorManager<'a> = DiversifyingNearestChildrenKnnCollectorManager<'a>;

  fn get_knn_collector_manager<IRC, SIM>(
    &self,
    k: usize,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::KnnCollectorManager<'_>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    DiversifyingNearestChildrenKnnCollectorManager::new(k, self.parents_filter.as_deref(), searcher)
  }

  fn approximate_search<IRC, SIM, B, Q>(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    accept_docs: Option<B>,
    visited_limit: usize,
    knn_collector_manager: &TimeLimitingKnnCollectorManager<Self::KnnCollectorManager<'_>, Q>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<TopDocs<ScoreDoc>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    B: Bits,
    Q: QueryTimeout,
    IndexSearcher<IRC, SIM>: Sync,
  {
    check_field(context.reader(), &self.base().field)?;
    let results = knn_collector_manager.delegate().new_collector(
      visited_limit,
      context,
      searcher,
      SearchNearestVectors {
        reader: context.reader(),
        query: &self.base,
        accept_docs,
        manager: knn_collector_manager,
      },
    )?;
    let Some(results) = results else {
      return Ok(NO_RESULTS.clone());
    };
    Ok(results)
  }

  type VectorScorer<LR: LeafReader> =
    <KnnByteVectorQuery as AbstractKnnVectorQuery>::VectorScorer<LR>;

  fn create_vector_scorer<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    fi: &FieldInfo,
  ) -> Result<Option<Self::VectorScorer<LR>>> {
    self.base.create_vector_scorer(context, fi)
  }
}

struct SearchNearestVectors<'a, LR, B, K, Q> {
  reader: &'a LR,
  query: &'a KnnByteVectorQuery,
  accept_docs: Option<B>,
  manager: &'a TimeLimitingKnnCollectorManager<K, Q>,
}

impl<LR: LeafReader, B: Bits, K, Q: QueryTimeout> KnnCollectorVisitor
  for SearchNearestVectors<'_, LR, B, K, Q>
{
  type Output = TopDocs<ScoreDoc>;

  fn visit<C: KnnCollector>(self, collector: C) -> Result<Self::Output> {
    match self.manager.wrap_collector(collector) {
      KnnCollectorEnum::A(collector) => self.search(collector),
      KnnCollectorEnum::B(collector) => self.search(collector),
    }
  }
}

impl<LR: LeafReader, B: Bits, K, Q> SearchNearestVectors<'_, LR, B, K, Q> {
  fn search<C: KnnCollector>(self, mut collector: C) -> Result<TopDocs<ScoreDoc>> {
    self.reader.search_nearest_vectors_u8(
      &self.query.base().field,
      self.query.target(),
      &mut collector,
      self.accept_docs,
    )?;
    collector.top_docs()
  }
}

impl QueryBase for DiversifyingChildrenByteKnnVectorQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = QueryWeight<IRC, SIM>;

  fn to_string(&self, _field: &str) -> Result<String> {
    let base = self.base();
    let mut buffer = String::new();
    buffer.push_str("DiversifyingChildrenByteKnnVectorQuery:");
    write!(
      buffer,
      "{}[{},...]",
      base.field,
      self.base.target()[0] as i8
    )?;
    write!(buffer, "[{}]", base.k)?;
    if let Some(filter) = &base.filter {
      write!(buffer, "[{}]", filter.to_string("")?)?;
    }
    Ok(buffer)
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.base.create_weight(searcher, score_mode, boost)
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    AbstractKnnVectorQuery::rewrite(self, searcher).map(Some)
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(&self.base().field) {
      visitor.visit_leaf(self.into())?;
    }
    Ok(())
  }
}

impl PartialEq for DiversifyingChildrenByteKnnVectorQuery {
  fn eq(&self, other: &Self) -> bool {
    if std::ptr::eq(self, other) {
      return true;
    }
    if self.base != other.base {
      return false;
    }
    self.base().k == other.base().k
      && self.parents_filter == other.parents_filter
      && self.base().filter == other.base().filter
      && self.base.target() == other.base.target()
  }
}

impl Eq for DiversifyingChildrenByteKnnVectorQuery {}

impl Hash for DiversifyingChildrenByteKnnVectorQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.parents_filter.hash(state);
    self.base().filter.hash(state);
    self.base().k.hash(state);
    self.base.target().hash(state);
  }
}

impl HasIdentity for DiversifyingChildrenByteKnnVectorQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl Accountable for DiversifyingChildrenByteKnnVectorQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    self.base.ram_bytes_used()
  }
}
