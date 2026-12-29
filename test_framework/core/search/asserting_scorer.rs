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

use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::doc_id_set_iterator::BitSetIteratorAccess;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::query_scorer::{BuiltinQueryScorer, IntoQueryScorer};
use crate::core::search::scorable::{ChildScorable, FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::scorer_types::ScorerTypes;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::search::test_scorer::TestScorer;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IteratorState {
  Approximating,
  Iterating,
  ShallowAdvancing,
  Finished,
}

#[derive(Debug)]
struct AssertingScorerState {
  state: IteratorState,
  doc: i32,
  min_competitive_score: f32,
  last_shallow_target: i32,
}

impl AssertingScorerState {
  fn new(doc: i32) -> Self {
    Self {
      state: IteratorState::Iterating,
      doc,
      min_competitive_score: 0.0,
      last_shallow_target: -1,
    }
  }
}

/// Wraps a Scorer with additional checks.
pub struct AssertingScorer {
  iterator_view: AssertingDocIdSetIterator,
  approximation_view: AssertingDocIdSetIterator,
  two_phase_view: AssertingTwoPhaseIterator,
  _random_seed: u64,
  in_: Rc<RefCell<Box<dyn TestScorer>>>,
  score_mode: ScoreMode,
  can_call_min_competitive_score: bool,
  state: Rc<RefCell<AssertingScorerState>>,
}

impl AssertingScorer {
  pub(crate) fn wrap<S: Scorer + 'static>(
    random_seed: u64,
    in_: S,
    score_mode: ScoreMode,
    can_call_min_competitive_score: bool,
  ) -> Self {
    let mut in_: Box<dyn TestScorer> = Box::new(in_);
    let doc = in_
      .scoring_doc_id()
      .expect("scoring_doc_id should be available");
    let in_ = Rc::new(RefCell::new(in_));
    let state = Rc::new(RefCell::new(AssertingScorerState::new(doc)));
    Self {
      iterator_view: AssertingDocIdSetIterator::new(in_.clone(), state.clone(), false),
      approximation_view: AssertingDocIdSetIterator::new(in_.clone(), state.clone(), true),
      two_phase_view: AssertingTwoPhaseIterator::from_shared(in_.clone(), state.clone()),
      _random_seed: random_seed,
      in_,
      score_mode,
      can_call_min_competitive_score,
      state,
    }
  }

  fn iterating(&mut self) -> Result<bool> {
    // A caching wrapper can obscure the iterator state. First rule out the two sentinel doc IDs.
    match (self).scoring_doc_id()? {
      -1 | NO_MORE_DOCS => Ok(false),
      _ => Ok(self.state.borrow().state == IteratorState::Iterating),
    }
  }
}

impl<ST: ScorerTypes> IntoQueryScorer<ST> for AssertingScorer {
  fn into_query_scorer(self) -> BuiltinQueryScorer<ST> {
    Box::new(self).into_query_scorer_from_box()
  }

  fn into_query_scorer_from_box(self: Box<Self>) -> BuiltinQueryScorer<ST> {
    let scorer: Box<dyn TestScorer> = self;
    scorer.into_query_scorer()
  }
}

impl FixedScore for AssertingScorer {
  fn set_score(&mut self, score: f32) -> Result<()> {
    self.in_.borrow_mut().set_score(score)
  }
}

impl Scorable for AssertingScorer {
  type Child<'a>
    = Box<dyn crate::test_framework::core::search::test_scorer::TestScorable + 'a>
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    assert!(self.score_mode.needs_scores());
    assert!(self.iterating()?, "{:?}", self.state.borrow().state);
    let score = self.in_.borrow_mut().score()?;
    assert!(!score.is_nan(), "NaN score");
    if self.state.borrow().last_shallow_target != -1 {
      let doc = (self).scoring_doc_id()?;
      assert!(score <= self.get_max_score(doc)?);
    }
    assert!(CoreHelper::compare_f32(score, 0.0).is_ge(), "{}", score);
    Ok(score)
  }

  fn set_min_competitive_score(&mut self, score: f32) -> Result<()> {
    assert_eq!(self.score_mode, ScoreMode::TopScores);
    assert!(self.can_call_min_competitive_score);
    assert!(!score.is_nan());
    assert!(score >= self.state.borrow().min_competitive_score);
    self.in_.borrow_mut().set_min_competitive_score(score)?;
    self.state.borrow_mut().min_competitive_score = score;
    Ok(())
  }

  fn get_children(&mut self) -> Result<Vec<ChildScorable<Self::Child<'_>>>> {
    // TODO: Expose the wrapped scorer as a child so collectors walking the scorer tree can see
    // it.
    todo!()
  }

  fn cost(&self) -> Result<i64> {
    Scorable::cost(&*self.in_.borrow())
  }
}

impl DocIdSetIterator for AssertingScorer {
  fn doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&self.iterator_view)
  }
  fn next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut self.iterator_view)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut self.iterator_view, target)
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut self.iterator_view, target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.iterator_view)
  }
}
impl crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions for AssertingScorer {}
impl crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for AssertingScorer {}
impl ApproximationDISI for AssertingScorer {
  fn approx_doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&{
      if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
        &self.approximation_view
      } else {
        &self.iterator_view
      }
    })
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut {
      if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
        &mut self.approximation_view
      } else {
        &mut self.iterator_view
      }
    })
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(
      &mut {
        if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
          &mut self.approximation_view
        } else {
          &mut self.iterator_view
        }
      },
      target,
    )
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(
      &mut {
        if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
          &mut self.approximation_view
        } else {
          &mut self.iterator_view
        }
      },
      target,
    )
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&{
      if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
        &self.approximation_view
      } else {
        &self.iterator_view
      }
    })
  }
}
impl ApproximationBitSetAccess for AssertingScorer {
  fn approx_is_bit_iter(&self) -> bool {
    BitSetIteratorAccess::is_bit_iter(&{
      if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
        &self.approximation_view
      } else {
        &self.iterator_view
      }
    })
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    BitSetIteratorAccess::get(
      &{
        if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
          &self.approximation_view
        } else {
          &self.iterator_view
        }
      },
      index,
    )
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    BitSetIteratorAccess::set_doc_id(
      &mut {
        if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
          &mut self.approximation_view
        } else {
          &mut self.iterator_view
        }
      },
      doc,
    )
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    BitSetIteratorAccess::bit_set_length(&{
      if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
        &self.approximation_view
      } else {
        &self.iterator_view
      }
    })
  }
}

impl TwoPhaseIterator for AssertingScorer {
  fn matches(&mut self) -> Result<bool> {
    if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
      self.two_phase_view.check_position();
      self.two_phase_view.matches()
    } else {
      Ok(true)
    }
  }
  fn match_cost(&self) -> f32 {
    if self.in_.borrow().has_two_phase_iterator() == TwoPhaseState::Yes {
      self.two_phase_view.match_cost()
    } else {
      0.0
    }
  }
}

impl Scorer for AssertingScorer {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    self.in_.borrow_mut().scoring_doc_id()
  }

  fn advance_shallow(&mut self, target: i32) -> Result<i32> {
    assert!(self.score_mode.needs_scores());
    {
      let state = self.state.borrow();
      assert!(
        target >= state.last_shallow_target,
        "called on decreasing targets: target = {} < last target = {}",
        target,
        state.last_shallow_target
      );
    }
    let doc_id = (self).scoring_doc_id()?;
    assert!(target >= doc_id, "target = {} < docID = {}", target, doc_id);
    let up_to = self.in_.borrow_mut().advance_shallow(target)?;
    assert!(up_to >= target, "upTo = {} < target = {}", up_to, target);
    let mut state = self.state.borrow_mut();
    state.last_shallow_target = target;
    if target != state.doc {
      state.state = IteratorState::ShallowAdvancing;
    }
    Ok(up_to)
  }

  fn get_max_score(&mut self, up_to: i32) -> Result<f32> {
    assert!(self.score_mode.needs_scores());
    let doc_id = self.in_.borrow_mut().scoring_doc_id()?;
    {
      let state = self.state.borrow();
      assert!(
        up_to >= state.last_shallow_target,
        "upTo = {} < last target = {}",
        up_to,
        state.last_shallow_target
      );
      assert!(
        doc_id >= 0 || state.last_shallow_target >= 0,
        "Cannot get max scores until the iterator is positioned or advanceShallow has been called"
      );
    }
    let max_score = self.in_.borrow_mut().get_max_score(up_to)?;
    assert!(!max_score.is_nan());
    Ok(max_score)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    self.in_.borrow().has_two_phase_iterator()
  }
}

#[doc(hidden)]
pub struct AssertingDocIdSetIterator {
  scorer: Rc<RefCell<Box<dyn TestScorer>>>,
  state: Rc<RefCell<AssertingScorerState>>,
  approximation: bool,
}

impl AssertingDocIdSetIterator {
  fn new(
    scorer: Rc<RefCell<Box<dyn TestScorer>>>,
    state: Rc<RefCell<AssertingScorerState>>,
    approximation: bool,
  ) -> Self {
    Self {
      scorer,
      state,
      approximation,
    }
  }
}

impl crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for AssertingDocIdSetIterator
{
}
impl crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for AssertingDocIdSetIterator {}

impl DocIdSetIterator for AssertingDocIdSetIterator {
  fn doc_id(&self) -> i32 {
    let scorer_doc = self
      .scorer
      .borrow_mut()
      .scoring_doc_id()
      .expect("scoring_doc_id should be available");
    let iterator_doc = if self.approximation {
      self.scorer.borrow().approx_doc_id()
    } else {
      self.scorer.borrow().doc_id()
    };
    assert_eq!(scorer_doc, iterator_doc);
    iterator_doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    {
      let state = self.state.borrow();
      assert_ne!(
        state.state,
        IteratorState::Finished,
        "nextDoc() called after NO_MORE_DOCS"
      );
      assert!(self.doc_id() + 1 >= state.last_shallow_target);
    }
    let next_doc = if self.approximation {
      self.scorer.borrow_mut().approx_next_doc()?
    } else {
      self.scorer.borrow_mut().next_doc()?
    };
    {
      let mut state = self.state.borrow_mut();
      assert!(
        next_doc > state.doc,
        "backwards nextDoc from {} to {}",
        state.doc,
        next_doc
      );
      state.state = if next_doc == NO_MORE_DOCS {
        IteratorState::Finished
      } else if self.approximation {
        IteratorState::Approximating
      } else {
        IteratorState::Iterating
      };
      assert_eq!(self.scorer.borrow_mut().scoring_doc_id()?, next_doc);
      state.doc = next_doc;
    }
    Ok(next_doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    {
      let state = self.state.borrow();
      assert_ne!(
        state.state,
        IteratorState::Finished,
        "advance() called after NO_MORE_DOCS"
      );
      assert!(
        target > state.doc,
        "target must be > docID(), got {} <= {}",
        target,
        state.doc
      );
      assert!(target >= state.last_shallow_target);
    }
    let advanced = if self.approximation {
      self.scorer.borrow_mut().approx_advance(target)?
    } else {
      self.scorer.borrow_mut().advance(target)?
    };
    {
      let mut state = self.state.borrow_mut();
      assert!(
        advanced >= target,
        "backwards advance from: {} to: {}",
        target,
        advanced
      );
      state.state = if advanced == NO_MORE_DOCS {
        IteratorState::Finished
      } else if self.approximation {
        IteratorState::Approximating
      } else {
        IteratorState::Iterating
      };
      assert_eq!(self.scorer.borrow_mut().scoring_doc_id()?, advanced);
      state.doc = advanced;
    }
    Ok(advanced)
  }

  fn cost(&self) -> Result<i64> {
    if self.approximation {
      self.scorer.borrow().approx_cost()
    } else {
      crate::core::search::doc_id_set_iterator::DocIdSetIterator::cost(&**self.scorer.borrow())
    }
  }
}

#[doc(hidden)]
pub struct AssertingTwoPhaseIterator {
  approximation_view: AssertingDocIdSetIterator,
  scorer: Rc<RefCell<Box<dyn TestScorer>>>,
  state: Rc<RefCell<AssertingScorerState>>,
}

impl AssertingTwoPhaseIterator {
  fn from_shared(
    scorer: Rc<RefCell<Box<dyn TestScorer>>>,
    state: Rc<RefCell<AssertingScorerState>>,
  ) -> Self {
    Self {
      approximation_view: AssertingDocIdSetIterator::new(scorer.clone(), state.clone(), true),
      scorer,
      state,
    }
  }

  fn check_position(&self) {
    let scorer_doc = self
      .scorer
      .borrow_mut()
      .scoring_doc_id()
      .expect("scoring_doc_id should be available");
    let approximation_doc = self.scorer.borrow().approx_doc_id();
    assert_eq!(approximation_doc, scorer_doc);
  }
}

impl ApproximationDISI for AssertingTwoPhaseIterator {
  fn approx_doc_id(&self) -> i32 {
    self.approximation_view.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.approximation_view.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation_view.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation_view.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.approximation_view.cost()
  }
}

impl ApproximationBitSetAccess for AssertingTwoPhaseIterator {
  fn approx_is_bit_iter(&self) -> bool {
    self.approximation_view.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.approximation_view.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.approximation_view.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.approximation_view.bit_set_length()
  }
}

impl TwoPhaseIterator for AssertingTwoPhaseIterator {
  fn matches(&mut self) -> Result<bool> {
    assert_eq!(
      self.state.borrow().state,
      IteratorState::Approximating,
      "{:?}",
      self.state.borrow().state
    );
    let matches = self.scorer.borrow_mut().matches()?;
    if matches {
      let doc = self.scorer.borrow().approx_doc_id();
      assert_eq!(self.scorer.borrow_mut().scoring_doc_id()?, doc);
      let mut state = self.state.borrow_mut();
      state.doc = doc;
      state.state = IteratorState::Iterating;
    }
    Ok(matches)
  }

  fn match_cost(&self) -> f32 {
    let match_cost = self.scorer.borrow().match_cost();
    assert!(!match_cost.is_nan());
    assert!(match_cost >= 0.0);
    match_cost
  }
}
