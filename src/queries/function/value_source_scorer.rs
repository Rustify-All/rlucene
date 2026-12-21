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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  AllDISI, BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::two_phase_iterator::{
  TwoPhaseIterator, TwoPhaseIteratorAsDocIdSetIterator, as_doc_id_set_iterator,
};
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::FunctionValues;

/// The matching rule of a ValueSourceScorer. A concrete type keeps the
/// range bounds and comparisons together when the scorer is used by a query.
pub trait ValueSourceMatcher<V> {
  fn matches(&mut self, values: &mut V, doc: i32) -> Result<bool>;
}

impl<V, F: FnMut(&mut V, i32) -> Result<bool>> ValueSourceMatcher<V> for F {
  fn matches(&mut self, values: &mut V, doc: i32) -> Result<bool> {
    self(values, doc)
  }
}

/// A [`Scorer`] that uses [`FunctionValues::float_val`] as the document score
/// and filters out documents that fail [`Self::matches`]. This scorer has a
/// [`TwoPhaseIterator`]. It works like `FunctionQuery` with an additional filter.
///
/// When scores are needed, the underlying value will likely be fetched or
/// computed twice, first to filter the document and then to return its score.
/// If this is expensive, consider wrapping the values in an implementation
/// that caches the current value.
///
/// See also `FunctionQuery`.
///
/// @lucene.experimental
pub struct ValueSourceScorer<V, M> {
  disi: TwoPhaseIteratorAsDocIdSetIterator<TwoPhaseIteratorImpl<V, M>>,
}

impl<V: FunctionValues, M: ValueSourceMatcher<V>> ValueSourceScorer<V, M> {
  // Fixed cost of a single iteration of the TwoPhaseIterator.
  const DEF_COST: f32 = 5.0;

  pub fn new<LR: LeafReader>(
    reader_context: &LeafReaderContext<LR>,
    values: V,
    matches: M,
    match_cost: Option<f32>,
  ) -> Result<Self> {
    // Every document is a candidate.
    let approximation = AllDISI::new(reader_context.reader().max_doc()?);
    let two_phase_iterator = TwoPhaseIteratorImpl {
      values,
      approximation,
      matches,
      match_cost,
    };
    Ok(Self {
      disi: as_doc_id_set_iterator(two_phase_iterator),
    })
  }

  // Java's protected FunctionValues values is owned by the two-phase iterator.
  pub(crate) fn values_mut(&mut self) -> &mut V {
    &mut self.two_phase_iterator().values
  }

  #[cfg(not(test))]
  pub(super) fn map_values<W: FunctionValues>(
    self,
    map: impl FnOnce(V) -> W,
  ) -> ValueSourceScorer<W, M>
  where
    M: ValueSourceMatcher<W>,
  {
    let tpi = self.disi.two_phase_iterator;
    ValueSourceScorer {
      disi: as_doc_id_set_iterator(TwoPhaseIteratorImpl {
        values: map(tpi.values),
        approximation: tpi.approximation,
        matches: tpi.matches,
        match_cost: tpi.match_cost,
      }),
    }
  }

  /// Decides whether document `doc` matches. [`TwoPhaseIterator::matches`]
  /// applies the same predicate to the current candidate.
  pub fn matches(&mut self, doc: i32) -> Result<bool> {
    self.two_phase_iterator().matches(doc)
  }

  fn two_phase_iterator(&mut self) -> &mut TwoPhaseIteratorImpl<V, M> {
    &mut self.disi.two_phase_iterator
  }
}

impl<V, M> DocIdSetIteratorExtensions for ValueSourceScorer<V, M> {}
impl<V, M> BitSetIteratorAccess for ValueSourceScorer<V, M> {}

impl<V: FunctionValues, M: ValueSourceMatcher<V>> DocIdSetIterator for ValueSourceScorer<V, M> {
  fn doc_id(&self) -> i32 {
    self.disi.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.disi.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.disi.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.disi.cost()
  }
}

impl<V: FunctionValues, M: ValueSourceMatcher<V>> TwoPhaseIterator for ValueSourceScorer<V, M> {
  fn matches(&mut self) -> Result<bool> {
    TwoPhaseIterator::matches(self.two_phase_iterator())
  }

  /// Returns the cost of confirming a match with this scorer's [`TwoPhaseIterator`].
  /// Supply a custom `match_cost` to [`Self::new`] to override the default estimate.
  ///
  /// @lucene.experimental
  fn match_cost(&self) -> f32 {
    self.disi.two_phase_iterator.match_cost()
  }
}

impl<V, M> FixedScore for ValueSourceScorer<V, M> {}

impl<V: FunctionValues, M: ValueSourceMatcher<V>> Scorable for ValueSourceScorer<V, M> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    // Same scoring as FunctionQuery, without qWeight.
    // TODO: Consider making qWeight configurable.
    let doc = self.disi.doc_id();
    let score = self.values_mut().float_val(doc)?;
    // Lucene's priority queues cannot handle NaN or negative infinity, so
    // map both to -f32::MAX. The comparison also rejects NaN because NaN
    // is never greater than any value, including negative infinity.
    Ok(if score > f32::NEG_INFINITY {
      score
    } else {
      -f32::MAX
    })
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<V: FunctionValues, M: ValueSourceMatcher<V>> Scorer for ValueSourceScorer<V, M> {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.doc_id())
  }

  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::Yes
  }
}

impl<V, M> ApproximationDISI for ValueSourceScorer<V, M> {
  fn approx_doc_id(&self) -> i32 {
    self.disi.two_phase_iterator.approx_doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.disi.two_phase_iterator.approx_next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.disi.two_phase_iterator.approx_advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.disi.two_phase_iterator.approx_slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.disi.two_phase_iterator.approx_cost()
  }
}

impl<V, M> ApproximationBitSetAccess for ValueSourceScorer<V, M> {
  fn approx_is_bit_iter(&self) -> bool {
    self.disi.two_phase_iterator.approx_is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.disi.two_phase_iterator.approx_get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.disi.two_phase_iterator.approx_set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.disi.two_phase_iterator.approx_bit_set_length()
  }
}

// Keep the values and predicate with the approximation. This replaces the
// reference to the enclosing scorer in Java's anonymous TwoPhaseIterator.
struct TwoPhaseIteratorImpl<V, M> {
  values: V,
  approximation: AllDISI,
  matches: M,
  match_cost: Option<f32>,
}

impl<V, M: ValueSourceMatcher<V>> TwoPhaseIteratorImpl<V, M> {
  fn matches(&mut self, doc: i32) -> Result<bool> {
    self.matches.matches(&mut self.values, doc)
  }
}

impl<V: FunctionValues, M: ValueSourceMatcher<V>> TwoPhaseIterator for TwoPhaseIteratorImpl<V, M> {
  fn matches(&mut self) -> Result<bool> {
    self.matches(self.approximation.doc_id())
  }

  fn match_cost(&self) -> f32 {
    // The default cost is the fixed iteration cost plus the cost reported
    // by the underlying FunctionValues.
    self
      .match_cost
      .unwrap_or_else(|| ValueSourceScorer::<V, M>::DEF_COST + self.values.cost())
  }
}

impl<V, M> ApproximationDISI for TwoPhaseIteratorImpl<V, M> {
  fn approx_doc_id(&self) -> i32 {
    self.approximation.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.approximation.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.approximation.cost()
  }
}

impl<V, M> ApproximationBitSetAccess for TwoPhaseIteratorImpl<V, M> {
  fn approx_is_bit_iter(&self) -> bool {
    self.approximation.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.approximation.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.approximation.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.approximation.bit_set_length()
  }
}
