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
use crate::core::index::BytesRef;
#[cfg(debug_assertions)]
use crate::core::index::BytesRefBuilder;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::boost_attribute::DEFAULT_BOOST;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query::MultiTermQuery;
use crate::core::search::query::Query;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_collecting_rewrite::{
  RewriteCursor, RewriteTermStateContext, TermCollectingRewrite, TermCollector,
};
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use std::collections::HashMap;
use std::sync::Arc;

/// Keeps the most competitive terms in a bounded priority queue for multi-term
/// rewrites, including span queries. Higher boosts win, with smaller term bytes
/// breaking ties. Emit the retained terms in byte order.
pub trait TopTermsRewrite: TermCollectingRewrite {
  /// Returns the requested number of terms to retain.
  fn get_size(&self) -> usize;
  /// Returns the rewrite-specific limit, such as
  /// [`get_max_clause_count`](crate::core::search::index_searcher::get_max_clause_count)
  /// for Boolean rewrites. The smaller of this and [`Self::get_size`] limits the queue.
  fn get_max_size(&self) -> usize;
  fn default_rewrite<IRC, Q, SIM>(
    &self,
    index_searcher: &IndexSearcher<IRC, SIM>,
    query: &Q,
  ) -> Result<Query>
  where
    SIM: Similarity,
    Q: MultiTermQuery,
    IRC: IndexReaderContext,
    Self: Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let max_size = std::cmp::min(self.get_size(), self.get_max_size());
    let mut builder = self.get_top_level_builder()?;
    let mut collector = TermCollectorImpl::new(max_size)?;
    self.collect_terms(
      index_searcher.get_top_reader_context(),
      query,
      &mut collector,
    )?;
    let keys = collector.take_sorted_terms();

    let mut visited_terms = collector.st_queue.compare.visited_terms;

    for (bytes, _) in keys {
      let Some(st) = visited_terms.remove(&bytes) else {
        return Err(LuceneError::illegal_state(
          "term not found in visited_terms",
        ));
      };
      let bytes = Arc::unwrap_or_clone(bytes);
      let term = Term::new(query.get_field(), bytes);

      // Allow negative boosts while ranking terms, but clamp them to zero when building clauses.
      self.add_clause_with_states(
        &mut builder,
        term,
        st.term_state.doc_freq()?,
        CoreHelper::max_f32(0.0, st.boost),
        Some(st.term_state),
      )?;
    }
    self.build(builder)
  }
}
struct ScoreTerm {
  pub boost: f32,
  pub term_state: TermStates,
}

impl ScoreTerm {
  pub fn new(term_state: TermStates) -> Self {
    Self {
      boost: 0.0,
      term_state,
    }
  }
}
type ScoreTermKey = Arc<BytesRef<Vec<u8>>>;
type ScoreTermQueueEntry = (ScoreTermKey, f32);
struct ScoreTermCmp {
  visited_terms: HashMap<ScoreTermKey, ScoreTerm>,
}
impl ScoreTermCmp {
  pub fn new() -> Self {
    Self {
      visited_terms: HashMap::new(),
    }
  }
}
impl Compare<ScoreTermQueueEntry> for ScoreTermCmp {
  fn less_than(&self, a: &ScoreTermQueueEntry, b: &ScoreTermQueueEntry) -> Result<bool> {
    if a.1 == b.1 {
      Ok(b.0 < a.0)
    } else {
      Ok(CoreHelper::compare_f32(a.1, b.1).is_lt())
    }
  }
}

pub(crate) struct TermCollectorImpl {
  // Only needed to check term order within each segment.
  #[cfg(debug_assertions)]
  last_term: Option<BytesRefBuilder<Vec<u8>>>,
  st_queue: PriorityQueue<ScoreTermQueueEntry, ScoreTermCmp>,
  reusable_term: Option<ScoreTerm>,
  max_size: usize,
  ord: usize,
}
impl TermCollectorImpl {
  pub(crate) fn new(max_size: usize) -> Result<Self> {
    let cmp = ScoreTermCmp::new();
    let queue_size = max_size
      .checked_add(1)
      .ok_or_else(|| LuceneError::illegal_argument("top terms queue size overflow"))?;
    let st_queue = PriorityQueue::new(queue_size.min(11), cmp)?;
    Ok(Self {
      #[cfg(debug_assertions)]
      last_term: None,
      st_queue,
      reusable_term: None,
      max_size,
      ord: 0,
    })
  }
}
impl TermCollectorImpl {
  fn take_sorted_terms(&mut self) -> Vec<ScoreTermQueueEntry> {
    let mut keys = self.st_queue.take_heap_array();
    keys.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    keys
  }

  #[cfg(debug_assertions)]
  fn compare_to_last_term(&mut self, t: Option<&BytesRef<Vec<u8>>>) -> Result<bool> {
    match (&mut self.last_term, t) {
      (None, Some(t)) => {
        let mut v = BytesRefBuilder::new();
        v.append(t)?;
        self.last_term = Some(v);
      },
      (_, None) => {
        self.last_term = None;
      },
      (Some(last_term), Some(t)) => {
        debug_assert!(last_term.get_bytes_ref().cmp(t).is_lt());
        last_term.copy_bytes_from_ref(t)?;
      },
    }

    Ok(true)
  }
}

impl TermCollectorImpl {
  #[cfg_attr(not(test), inline)]
  fn collect_from_cursor<C, IRC>(
    &mut self,
    bytes: &BytesRef<Vec<u8>>,
    terms_enum: &mut C,
    top_reader_context: &IRC,
  ) -> Result<bool>
  where
    C: RewriteCursor + ?Sized,
    IRC: RewriteTermStateContext + ?Sized,
  {
    let boost = match terms_enum.current_boost() {
      Ok(boost) => boost,
      Err(error) if matches!(error.kind(), LuceneErrorKind::UnsupportedOperation(_)) => {
        DEFAULT_BOOST
      },
      Err(e) => return Err(e),
    };

    #[cfg(debug_assertions)]
    // Each segment must supply terms in strictly increasing byte order.
    debug_assert!(self.compare_to_last_term(Some(bytes))?);

    if self.st_queue.size() == self.max_size {
      let (key, threshold_boost) = self
        .st_queue
        .top()
        .ok_or_else(|| LuceneError::illegal_state("PriorityQueue is empty"))?;
      debug_assert_eq!(
        self
          .st_queue
          .compare
          .visited_terms
          .get(key)
          .map(|term| term.boost.to_bits()),
        Some(threshold_boost.to_bits())
      );
      if boost < *threshold_boost {
        return Ok(true);
      }
      if boost == *threshold_boost && bytes.cmp(key) == std::cmp::Ordering::Greater {
        return Ok(true);
      }
    }

    let state = terms_enum.current_term_state()?;
    // A term already in the queue only needs this segment's state and statistics.
    if let Some(t) = self.st_queue.compare.visited_terms.get_mut(bytes) {
      debug_assert!(t.boost == boost);
      t.term_state.register_with_stats(
        state,
        self.ord,
        terms_enum.current_doc_freq()?,
        terms_enum.current_total_term_freq()?,
      );
    } else {
      // Allocate term state lazily, reusing a previous eviction when available.
      let mut st = if let Some(mut st) = self.reusable_term.take() {
        top_reader_context.rebind_term_states(&mut st.term_state)?;
        st
      } else {
        ScoreTerm::new(top_reader_context.new_term_states()?)
      };
      st.boost = boost;
      debug_assert!(st.term_state.doc_freq()? == 0);
      st.term_state.register_with_stats(
        state,
        self.ord,
        terms_enum.current_doc_freq()?,
        terms_enum.current_total_term_freq()?,
      );
      // Keep an owned key because advancing the terms enum can reuse its byte buffer.
      let owned = Arc::new(bytes.clone());
      self
        .st_queue
        .compare
        .visited_terms
        .insert(Arc::clone(&owned), st);
      self
        .st_queue
        .add_with_growth((owned, boost), self.max_size + 1)?;

      // Inserting a competitive term into a full queue displaces the weakest entry.
      if self.st_queue.size() > self.max_size {
        let dropped = self
          .st_queue
          .pop()?
          .ok_or_else(|| LuceneError::illegal_state("PriorityQueue is empty"))?;
        self.reusable_term = self.st_queue.compare.visited_terms.remove(&dropped.0);
        if let Some(st) = &mut self.reusable_term {
          // Clear the evicted term's statistics and segment states before reuse.
          st.term_state.clear();
        }
      }

      debug_assert!(self.st_queue.size() <= self.max_size);

      // Give fuzzy enumeration the weakest retained boost and its tie-break term so it can prune.
      if self.st_queue.size() == self.max_size {
        let (key, threshold_boost) = self
          .st_queue
          .top()
          .ok_or_else(|| LuceneError::illegal_state("PriorityQueue is empty"))?;
        debug_assert_eq!(
          self
            .st_queue
            .compare
            .visited_terms
            .get(key)
            .map(|term| term.boost.to_bits()),
          Some(threshold_boost.to_bits())
        );
        match terms_enum.set_competitive_threshold(*threshold_boost, key.as_ref()) {
          Ok(_) => {},
          Err(error) if matches!(error.kind(), LuceneErrorKind::UnsupportedOperation(_)) => {},
          Err(e) => return Err(e),
        }
      }
    }

    Ok(true)
  }
}

impl TermCollector for TermCollectorImpl {
  fn set_reader_context<LR>(&mut self, context: &LeafReaderContext<LR>) -> Result<()>
  where
    LR: LeafReader,
  {
    self.ord = context.ord;
    Ok(())
  }

  fn collect<TE, IRC>(
    &mut self,
    bytes: &BytesRef<Vec<u8>>,
    terms_enum: &mut TE,
    top_reader_context: &IRC,
  ) -> Result<bool>
  where
    TE: TermsEnum,
    IRC: IndexReaderContext,
  {
    #[cfg(test)]
    let terms_enum: &mut dyn RewriteCursor = terms_enum;
    #[cfg(test)]
    let top_reader_context: &dyn RewriteTermStateContext = top_reader_context;
    self.collect_from_cursor(bytes, terms_enum, top_reader_context)
  }

  fn set_next_enum<TE>(&mut self, _terms_enum: &mut TE) -> Result<()>
  where
    TE: TermsEnum,
  {
    #[cfg(debug_assertions)]
    debug_assert!(self.compare_to_last_term(None)?);
    Ok(())
  }
}
