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

use crate::core::index::postings_enum::PostingsEnum;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::conjunction_disi::{ConjunctionDISI, ConjunctionDISIEnum};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_query::SpanQuerySpans;
use crate::queries::span::spans::Spans;

/// Shared state for near and containment queries that require all child spans
/// to match a document. Candidate advancement confirms the child spans.
/// Exact advancement also calls the enclosing query's position matcher.
pub(super) struct ConjunctionSpans<P: PostingsEnum> {
  // The first start position is ready for next_start_position().
  pub(super) at_first_in_current_doc: bool,
  // At least one child has exhausted its positions in the current document.
  pub(super) one_exhausted_in_current_doc: bool,
  // Advance to the next document with all clauses. The conjunction owns
  // the child cursors, which are also used to read positions in query order.
  conjunction: ConjunctionDISI<SpanApproximation<P>>,
  // Confirm the cheapest matches first, preserving insertion order for equal costs.
  two_phase_iterators: Vec<usize>,
  pub(super) match_cost: f32,
}

// Forward shared document iteration while each variant implements position matching.
macro_rules! impl_near_spans_base {
  ($spans:ident $(, const $mode:ident: bool)?) => {
    impl<P: PostingsEnum $(, const $mode: bool)?> DocIdSetIteratorExtensions
      for $spans<P $(, $mode)?> {}
    impl<P: PostingsEnum $(, const $mode: bool)?> BitSetIteratorAccess
      for $spans<P $(, $mode)?> {}

    impl<P: PostingsEnum $(, const $mode: bool)?> DocIdSetIterator for $spans<P $(, $mode)?> {
      fn doc_id(&self) -> i32 {
        self.base.doc_id()
      }

      fn next_doc(&mut self) -> Result<i32> {
        ConjunctionSpans::next_doc(
          self,
          |near| &mut near.base,
          Self::two_phase_current_doc_matches,
        )
      }

      fn advance(&mut self, target: i32) -> Result<i32> {
        ConjunctionSpans::advance(
          self,
          target,
          |near| &mut near.base,
          Self::two_phase_current_doc_matches,
        )
      }

      fn cost(&self) -> Result<i64> {
        self.base.cost()
      }
    }

    impl<P: PostingsEnum $(, const $mode: bool)?> ApproximationDISI for $spans<P $(, $mode)?> {
      fn approx_doc_id(&self) -> i32 {
        self.base.doc_id()
      }

      fn approx_next_doc(&mut self) -> Result<i32> {
        self.base.confirm_sub_spans(DocIdSetIterator::next_doc)
      }

      fn approx_advance(&mut self, target: i32) -> Result<i32> {
        self
          .base
          .confirm_sub_spans(|conjunction| conjunction.advance(target))
      }

      fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
        self.base.slow_advance_candidate(target)
      }

      fn approx_cost(&self) -> Result<i64> {
        self.base.cost()
      }
    }

    impl<P: PostingsEnum $(, const $mode: bool)?> ApproximationBitSetAccess
      for $spans<P $(, $mode)?> {
      fn approx_is_bit_iter(&self) -> bool {
        self.is_bit_iter()
      }

      fn approx_get(&self, index: usize) -> Result<bool> {
        self.get(index)
      }

      fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
        self.set_doc_id(doc)
      }

      fn approx_bit_set_length(&self) -> Result<usize> {
        self.bit_set_length()
      }
    }

    /// Provides the two-phase view of this conjunction of spans.
    impl<P: PostingsEnum $(, const $mode: bool)?> TwoPhaseIterator for $spans<P $(, $mode)?> {
      fn matches(&mut self) -> Result<bool> {
        self.two_phase_current_doc_matches()
      }

      fn match_cost(&self) -> f32 {
        self.base.match_cost
      }
    }
  };
}

pub(super) use impl_near_spans_base;

impl<P: PostingsEnum> ConjunctionSpans<P> {
  pub(super) fn new(sub_spans: Vec<SpanQuerySpans<P>>) -> Result<Self> {
    if sub_spans.len() < 2 {
      return Err(LuceneError::illegal_argument(format!(
        "Less than 2 subSpans.size():{}",
        sub_spans.len()
      )));
    }
    // Keep each child intact and intersect its approximation. The conjunction
    // retains the children in query order for position iteration.
    let iterators = sub_spans
      .into_iter()
      .map(|spans| SpanApproximation { spans })
      .collect();
    let ConjunctionDISIEnum::A(conjunction) = ConjunctionDISI::create_conjunction(iterators)?
    else {
      return Err(LuceneError::illegal_state(
        "Span approximations do not support bit-set access",
      ));
    };

    // Sum each child's match_cost for two-phase spans and positions_cost for
    // exact spans. The two-phase view needs this sum in query order.
    // Compute it once at construction, independently of confirmation order.
    let mut two_phase_iterators = Vec::new();
    let mut match_cost = 0.0;
    for (index, child) in conjunction.all_disi.iter().enumerate() {
      match_cost += if child.spans.has_two_phase_iterator() {
        two_phase_iterators.push(index);
        child.spans.match_cost()
      } else {
        child.spans.positions_cost()
      };
    }
    two_phase_iterators.sort_by(|&a, &b| {
      CoreHelper::compare_f32(
        conjunction.all_disi[a].spans.match_cost(),
        conjunction.all_disi[b].spans.match_cost(),
      )
    });

    Ok(Self {
      // Ensure that start and end positions are -1 on document -1.
      at_first_in_current_doc: true,
      one_exhausted_in_current_doc: false,
      conjunction,
      two_phase_iterators,
      match_cost,
    })
  }

  pub(super) fn sub_spans(&self) -> &[SpanApproximation<P>] {
    &self.conjunction.all_disi
  }

  pub(super) fn get_sub_spans(&mut self) -> &mut [SpanApproximation<P>] {
    &mut self.conjunction.all_disi
  }

  pub(super) fn positions_cost(&self) -> f32 {
    // Conjunction spans always expose a two-phase iterator.
    panic_invariant!(
      "positions_cost is only called when as_two_phase_iterator returns None",
      "Conjunction spans do not expose a positions cost"
    )
  }

  pub(super) fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    for child in &mut self.conjunction.all_disi {
      child.spans.collect(collector)?;
    }
    Ok(())
  }

  // Advance once as requested, then skip any documents rejected by a child.
  pub(super) fn confirm_sub_spans<Advance>(&mut self, advance: Advance) -> Result<i32>
  where
    Advance: FnOnce(&mut ConjunctionDISI<SpanApproximation<P>>) -> Result<i32>,
  {
    let mut doc = advance(&mut self.conjunction)?;
    'candidate: while doc != NO_MORE_DOCS {
      for &index in &self.two_phase_iterators {
        if !self.conjunction.all_disi[index].spans.matches()? {
          doc = self.conjunction.next_doc()?;
          continue 'candidate;
        }
      }
      return Ok(doc);
    }
    Ok(NO_MORE_DOCS)
  }

  pub(super) fn doc_id(&self) -> i32 {
    self.conjunction.doc_id()
  }

  pub(super) fn cost(&self) -> Result<i64> {
    self.conjunction.cost()
  }

  pub(super) fn next_doc<N, Base, Matches>(
    near: &mut N,
    base: Base,
    two_phase_current_doc_matches: Matches,
  ) -> Result<i32>
  where
    Base: Fn(&mut N) -> &mut Self,
    Matches: FnMut(&mut N) -> Result<bool>,
  {
    let doc = base(near).confirm_sub_spans(DocIdSetIterator::next_doc)?;
    Self::to_match_doc(near, doc, base, two_phase_current_doc_matches)
  }

  pub(super) fn advance<N, Base, Matches>(
    near: &mut N,
    target: i32,
    base: Base,
    two_phase_current_doc_matches: Matches,
  ) -> Result<i32>
  where
    Base: Fn(&mut N) -> &mut Self,
    Matches: FnMut(&mut N) -> Result<bool>,
  {
    let doc = base(near).confirm_sub_spans(|conjunction| conjunction.advance(target))?;
    Self::to_match_doc(near, doc, base, two_phase_current_doc_matches)
  }

  // The short base borrow ends before testing positions on the whole Near.
  fn to_match_doc<N, Base, Matches>(
    near: &mut N,
    mut doc: i32,
    base: Base,
    mut two_phase_current_doc_matches: Matches,
  ) -> Result<i32>
  where
    Base: Fn(&mut N) -> &mut Self,
    Matches: FnMut(&mut N) -> Result<bool>,
  {
    if doc != NO_MORE_DOCS {
      base(near).one_exhausted_in_current_doc = false;
      while !two_phase_current_doc_matches(near)? {
        doc = base(near).confirm_sub_spans(DocIdSetIterator::next_doc)?;
        if doc == NO_MORE_DOCS {
          break;
        }
      }
    }
    Ok(doc)
  }

  pub(super) fn slow_advance_candidate(&mut self, target: i32) -> Result<i32> {
    debug_assert!(self.doc_id() < target);
    loop {
      let doc = self.confirm_sub_spans(DocIdSetIterator::next_doc)?;
      if doc >= target {
        return Ok(doc);
      }
    }
  }
}

// Like ScorerDisi, only candidate document iteration is passed to the
// conjunction. The same span cursor supplies confirmation and positions.
// Without an approximation, the child iterator itself supplies the documents.
pub(super) struct SpanApproximation<P: PostingsEnum> {
  pub(super) spans: SpanQuerySpans<P>,
}

impl<P: PostingsEnum> BitSetIteratorAccess for SpanApproximation<P> {}
impl<P: PostingsEnum> DocIdSetIteratorExtensions for SpanApproximation<P> {}

impl<P: PostingsEnum> DocIdSetIterator for SpanApproximation<P> {
  fn doc_id(&self) -> i32 {
    self.spans.approx_doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.spans.approx_next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.spans.approx_advance(target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    self.spans.approx_slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.spans.approx_cost()
  }
}
