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

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ExtendedIntervalsSource {
  source: Box<IntervalsSourceEnum>,
  before: i32,
  after: i32,
}

impl ExtendedIntervalsSource {
  pub(super) fn new(source: IntervalsSourceEnum, before: i32, after: i32) -> Self {
    Self {
      source: Box::new(source),
      before,
      after,
    }
  }
}

impl IntervalsSource for ExtendedIntervalsSource {
  type Iter<LR: LeafReader> = ExtendedIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = AsMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    let Some(input) = self.source.intervals(field, ctx)? else {
      return Ok(None);
    };
    Ok(Some(ExtendedIntervalIterator::new(
      input,
      self.before,
      self.after,
    )))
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
    let in_no_offsets = WithoutOffsetsMatchesIterator::new(input);
    let wrapped = ExtendedIntervalIterator::new(
      IntervalMatches::wrap_matches(in_no_offsets, doc).into(),
      self.before,
      self.after,
    );
    IntervalMatches::as_matches(wrapped, doc)
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    self.source.visit(field, visitor)
  }

  fn min_extent(&self) -> i32 {
    let extent = self
      .before
      .wrapping_add(self.source.min_extent())
      .wrapping_add(self.after);
    if extent < 0 { i32::MAX } else { extent }
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    let inner = self.source.pull_up_disjunctions()?;
    if inner.is_empty() {
      return Ok(vec![IntervalsSourceEnum::Extend(self.clone())]);
    }
    let mut extended = Vec::with_capacity(inner.len());
    for source in inner {
      let source = Intervals::extend(source, self.before, self.after).into();
      if !extended.contains(&source) {
        extended.push(source);
      }
    }
    Ok(extended)
  }
}

impl ExtendedIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    Ok(format!(
      "EXTEND({},{},{})",
      self.source.description()?,
      self.before,
      self.after
    ))
  }
}

// ExtendedIntervalsSource::matches uses this iterator to suppress offsets.
pub struct WithoutOffsetsMatchesIterator<P> {
  source: Box<IntervalMatchesIteratorEnum<P>>,
}

impl<P> WithoutOffsetsMatchesIterator<P> {
  fn new(source: IntervalMatchesIteratorEnum<P>) -> Self {
    Self {
      source: Box::new(source),
    }
  }

  pub(super) fn source(&self) -> &IntervalMatchesIteratorEnum<P> {
    &self.source
  }
}

impl<P: PostingsEnum> IntervalMatchesIterator for WithoutOffsetsMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    self.source.gaps()
  }

  fn width(&self) -> Result<i32> {
    self.source.width()
  }
}

impl<P: PostingsEnum> MatchesIterator for WithoutOffsetsMatchesIterator<P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    self.source.next()
  }

  fn start_position(&self) -> Result<i32> {
    self.source.start_position()
  }

  fn end_position(&self) -> Result<i32> {
    self.source.end_position()
  }

  fn start_offset(&self) -> Result<i32> {
    // We could keep the start offset when before == 0, but keep both offsets consistent.
    Ok(-1)
  }

  fn end_offset(&self) -> Result<i32> {
    // We could keep the end offset when after == 0, but keep both offsets consistent.
    Ok(-1)
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    self.source.sub_matches()
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    self.source.get_query()
  }
}
