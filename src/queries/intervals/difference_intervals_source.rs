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
pub(super) struct DifferenceIntervalsSource {
  minuend: Box<IntervalsSourceEnum>,
  subtrahend: Box<IntervalsSourceEnum>,
}

impl DifferenceIntervalsSource {
  pub(super) fn new(minuend: IntervalsSourceEnum, subtrahend: IntervalsSourceEnum) -> Self {
    Self {
      minuend: Box::new(minuend),
      subtrahend: Box::new(subtrahend),
    }
  }

  pub(super) fn intervals<LR, F, I>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    combine: F,
  ) -> Result<Option<IntervalIteratorEnum<LRPosting<LR>>>>
  where
    LR: LeafReader,
    F: FnOnce(IntervalIteratorEnum<LRPosting<LR>>, IntervalIteratorEnum<LRPosting<LR>>) -> I,
    I: IntervalIterator + Into<IntervalIteratorEnum<LRPosting<LR>>>,
  {
    let Some(minuend) = self.minuend.intervals(field, ctx)? else {
      return Ok(None);
    };
    let Some(subtrahend) = self.subtrahend.intervals(field, ctx)? else {
      return Ok(Some(minuend));
    };
    Ok(Some(combine(minuend, subtrahend).into()))
  }

  pub(super) fn matches<LR, F, I>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
    combine: F,
  ) -> Result<Option<IntervalMatchesIteratorEnum<LRPosting<LR>>>>
  where
    LR: LeafReader,
    F: FnOnce(IntervalIteratorEnum<LRPosting<LR>>, IntervalIteratorEnum<LRPosting<LR>>) -> I,
    I: IntervalIterator + Into<IntervalIteratorEnum<LRPosting<LR>>>,
  {
    let Some(minuend) = self.minuend.matches(field, ctx, doc)? else {
      return Ok(None);
    };
    let Some(subtrahend) = self.subtrahend.matches(field, ctx, doc)? else {
      return Ok(Some(minuend));
    };
    let difference = combine(
      IntervalMatches::wrap_matches(minuend, doc).into(),
      IntervalMatches::wrap_matches(subtrahend, doc).into(),
    );
    Ok(IntervalMatches::as_matches(difference, doc)?.map(IntervalMatchesIteratorEnum::AsMatches))
  }

  pub(super) fn visit<QV: QueryVisitor, S: Into<IntervalsSourceEnum>>(
    &self,
    field: &str,
    source: S,
    visitor: &mut QV,
  ) -> Result<()> {
    let query = IntervalQuery::new(field, source)?;
    self.minuend.visit(
      field,
      &mut visitor.get_sub_visitor(Occur::Must, (&query).into()),
    )?;
    self.subtrahend.visit(
      field,
      &mut visitor.get_sub_visitor(Occur::MustNot, (&query).into()),
    )
  }

  pub(super) fn min_extent(&self) -> i32 {
    self.minuend.min_extent()
  }

  pub(super) fn description(&self, name: &str) -> Result<String> {
    Ok(format!(
      "{name}({},{})",
      self.minuend.description()?,
      self.subtrahend.description()?
    ))
  }
}
