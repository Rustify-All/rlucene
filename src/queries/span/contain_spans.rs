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
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::conjunction_spans::{ConjunctionSpans, impl_near_spans_base};
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_query::SpanQuerySpans;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use std::fmt::{Display, Formatter, Result as FormatResult};

/// Intersects candidate documents while exposing the positions of the selected
/// child. The same conjunction-owned cursors supply positions and postings.
///
/// `RETURN_BIG` selects the containing spans for `SpanContainingQuery` and
/// the contained spans for `SpanWithinQuery` at compile time.
pub(super) struct ContainSpans<P: PostingsEnum, const RETURN_BIG: bool> {
  base: ConjunctionSpans<P>,
}

impl<P: PostingsEnum, const RETURN_BIG: bool> ContainSpans<P, RETURN_BIG> {
  pub(super) fn new(big: SpanQuerySpans<P>, little: SpanQuerySpans<P>) -> Result<Self> {
    Ok(Self {
      base: ConjunctionSpans::new(vec![big, little])?,
    })
  }

  fn two_phase_current_doc_matches(&mut self) -> Result<bool> {
    self.base.one_exhausted_in_current_doc = false;
    debug_assert_eq!(self.base.sub_spans()[1].spans.start_position(), -1);
    let (big, little) = self.base.get_sub_spans().split_at_mut(1);
    let (big, little) = (&mut big[0].spans, &mut little[0].spans);
    if !RETURN_BIG {
      while little.next_start_position()? != NO_MORE_POSITIONS {
        while big.end_position() < little.end_position() {
          if big.next_start_position()? == NO_MORE_POSITIONS {
            self.base.one_exhausted_in_current_doc = true;
            return Ok(false);
          }
        }
        if big.start_position() <= little.start_position() {
          self.base.at_first_in_current_doc = true;
          return Ok(true);
        }
      }
    } else {
      while big.next_start_position()? != NO_MORE_POSITIONS {
        while little.start_position() < big.start_position() {
          if little.next_start_position()? == NO_MORE_POSITIONS {
            self.base.one_exhausted_in_current_doc = true;
            return Ok(false);
          }
        }
        if big.end_position() >= little.end_position() {
          self.base.at_first_in_current_doc = true;
          return Ok(true);
        }
      }
    }
    self.base.one_exhausted_in_current_doc = true;
    Ok(false)
  }

  fn source_spans(&self) -> &SpanQuerySpans<P> {
    let index = if RETURN_BIG { 0 } else { 1 };
    &self.base.sub_spans()[index].spans
  }
}

impl_near_spans_base!(ContainSpans, const RETURN_BIG: bool);

impl<P: PostingsEnum, const RETURN_BIG: bool> Spans for ContainSpans<P, RETURN_BIG> {
  fn next_start_position(&mut self) -> Result<i32> {
    if self.base.at_first_in_current_doc {
      self.base.at_first_in_current_doc = false;
      return Ok(self.source_spans().start_position());
    }
    let (big, little) = self.base.get_sub_spans().split_at_mut(1);
    let (big, little) = (&mut big[0].spans, &mut little[0].spans);
    if !RETURN_BIG {
      while little.next_start_position()? != NO_MORE_POSITIONS {
        while big.end_position() < little.end_position() {
          if big.next_start_position()? == NO_MORE_POSITIONS {
            self.base.one_exhausted_in_current_doc = true;
            return Ok(NO_MORE_POSITIONS);
          }
        }
        if big.start_position() <= little.start_position() {
          return Ok(little.start_position());
        }
      }
    } else {
      while big.next_start_position()? != NO_MORE_POSITIONS {
        while little.start_position() < big.start_position() {
          if little.next_start_position()? == NO_MORE_POSITIONS {
            self.base.one_exhausted_in_current_doc = true;
            return Ok(NO_MORE_POSITIONS);
          }
        }
        if big.end_position() >= little.end_position() {
          return Ok(big.start_position());
        }
      }
    }
    self.base.one_exhausted_in_current_doc = true;
    Ok(NO_MORE_POSITIONS)
  }

  fn start_position(&self) -> i32 {
    if self.base.at_first_in_current_doc {
      -1
    } else if self.base.one_exhausted_in_current_doc {
      NO_MORE_POSITIONS
    } else {
      self.source_spans().start_position()
    }
  }

  fn end_position(&self) -> i32 {
    if self.base.at_first_in_current_doc {
      -1
    } else if self.base.one_exhausted_in_current_doc {
      NO_MORE_POSITIONS
    } else {
      self.source_spans().end_position()
    }
  }

  fn width(&self) -> i32 {
    self.source_spans().width()
  }

  fn collect<V: SpanCollector>(&mut self, collector: &mut V) -> Result<()> {
    self.base.collect(collector)
  }

  fn positions_cost(&self) -> f32 {
    self.base.positions_cost()
  }

  fn has_two_phase_iterator(&self) -> bool {
    true
  }
}

impl<P: PostingsEnum, const RETURN_BIG: bool> Display for ContainSpans<P, RETURN_BIG> {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> FormatResult {
    write!(
      formatter,
      "ContainSpans(doc={},start={},end={})",
      self.doc_id(),
      self.start_position(),
      self.end_position(),
    )
  }
}
