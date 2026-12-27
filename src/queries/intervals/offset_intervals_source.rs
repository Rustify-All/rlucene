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

use super::*;
use std::fmt::{self, Display, Formatter};

/// Tracks a reference source and produces a pseudo-interval one position
/// before or after each interval from that source.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct OffsetIntervalsSource<'a> {
  source: &'a IntervalsSourceEnum,
  before: bool,
}

impl<'a> OffsetIntervalsSource<'a> {
  pub(super) fn new(source: &'a IntervalsSourceEnum, before: bool) -> Self {
    Self { source, before }
  }

  fn offset<P>(&self, input: IntervalIteratorEnum<P>) -> OffsetIntervalIterator<P> {
    OffsetIntervalIterator {
      input: Box::new(input),
      before: self.before,
    }
  }
}

impl IntervalsSource for OffsetIntervalsSource<'_> {
  type Iter<LR: LeafReader> = OffsetIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = AsMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    let Some(input) = self.source.intervals(field, ctx)? else {
      return Ok(None);
    };
    Ok(Some(self.offset(input)))
  }

  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    let Some(input) = self.source.matches(field, ctx, doc)? else {
      return Ok(None);
    };
    let wrapped = self.offset(IntervalMatches::wrap_matches(input, doc).into());
    IntervalMatches::as_matches(wrapped, doc)
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    let parent = IntervalQuery::new(
      field,
      IntervalsSourceEnum::Offset(Box::new(self.source.clone()), self.before),
    )?;
    self.source.visit(
      field,
      &mut visitor.get_sub_visitor(Occur::Must, (&parent).into()),
    )
  }

  fn min_extent(&self) -> i32 {
    1
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::Offset(
      Box::new(self.source.clone()),
      self.before,
    )])
  }
}

impl OffsetIntervalsSource<'_> {
  pub(super) fn description(&self) -> Result<String> {
    let name = if self.before {
      "PRECEDING"
    } else {
      "FOLLOWING"
    };
    Ok(format!("{name}({})", self.source.description()?))
  }
}

pub struct OffsetIntervalIterator<P> {
  pub(super) input: Box<IntervalIteratorEnum<P>>,
  before: bool,
}

impl<P: PostingsEnum> IntervalIterator for OffsetIntervalIterator<P> {
  fn start(&self) -> Result<i32> {
    Ok(if self.before {
      match self.input.start()? {
        -1 => -1,
        NO_MORE_INTERVALS => NO_MORE_INTERVALS,
        position => position.wrapping_sub(1).max(0),
      }
    } else {
      match self.input.end()?.wrapping_add(1) {
        0 => -1,
        position if position < 0 => NO_MORE_INTERVALS, // overflow
        NO_MORE_INTERVALS => NO_MORE_INTERVALS - 1,
        position => position,
      }
    })
  }

  fn end(&self) -> Result<i32> {
    self.start()
  }

  fn gaps(&self) -> Result<i32> {
    Ok(0)
  }

  fn next_interval(&mut self) -> Result<i32> {
    self.input.next_interval()?;
    self.start()
  }

  fn match_cost(&self) -> f32 {
    self.input.match_cost()
  }
}

impl<P> DocIdSetIteratorExtensions for OffsetIntervalIterator<P> {}
impl<P> BitSetIteratorAccess for OffsetIntervalIterator<P> {}

impl<P: PostingsEnum> DocIdSetIterator for OffsetIntervalIterator<P> {
  fn doc_id(&self) -> i32 {
    self.input.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.input.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.input.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.input.cost()
  }
}

impl<P: PostingsEnum> Display for OffsetIntervalIterator<P> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "{}:[{}->{}]",
      self.doc_id(),
      self.start().map_err(|_| std::fmt::Error)?,
      self.end().map_err(|_| std::fmt::Error)?
    )
  }
}
