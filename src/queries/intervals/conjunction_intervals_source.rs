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
pub(super) struct ConjunctionIntervalsSource {
  pub(super) sub_sources: Vec<IntervalsSourceEnum>,
}

impl ConjunctionIntervalsSource {
  pub(super) fn new(sub_sources: Vec<IntervalsSourceEnum>) -> Self {
    debug_assert!(sub_sources.len() > 1);
    Self { sub_sources }
  }

  pub(super) fn visit<QV: QueryVisitor, S: Into<IntervalsSourceEnum>>(
    &self,
    field: &str,
    visitor: &mut QV,
    source: S,
  ) -> Result<()> {
    let parent = IntervalQuery::new(field, source)?;
    let mut v = visitor.get_sub_visitor(Occur::Must, (&parent).into());
    for source in &self.sub_sources {
      source.visit(field, &mut v)?;
    }
    Ok(())
  }

  pub(super) fn intervals<LR: LeafReader, F, I>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    combine: F,
  ) -> Result<Option<I>>
  where
    F: FnOnce(Vec<IntervalIteratorEnum<LRPosting<LR>>>) -> Result<I>,
    I: IntervalIterator,
  {
    let mut sub_intervals = Vec::new();
    for source in &self.sub_sources {
      let Some(it) = source.intervals(field, ctx)? else {
        return Ok(None);
      };
      sub_intervals.push(it);
    }
    combine(sub_intervals).map(Some)
  }

  /// Creates a matches iterator from an interval iterator already advanced
  /// to the document and its first valid interval. The wrapped iterators
  /// own the matches iterators for all sub-sources.
  pub(super) fn create_matches_iterator<P>(
    it: IntervalIteratorEnum<P>,
  ) -> Result<ConjunctionMatchesIterator<P>> {
    Ok(ConjunctionMatchesIterator::new(it, false))
  }

  pub(super) fn matches<LR: LeafReader, F, I, M>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
    combine: F,
    create_matches_iterator: M,
  ) -> Result<Option<ConjunctionMatchesIterator<LRPosting<LR>>>>
  where
    F: FnOnce(Vec<IntervalIteratorEnum<LRPosting<LR>>>) -> Result<I>,
    I: IntervalIterator + Into<IntervalIteratorEnum<LRPosting<LR>>>,
    M: FnOnce(
      IntervalIteratorEnum<LRPosting<LR>>,
    ) -> Result<ConjunctionMatchesIterator<LRPosting<LR>>>,
  {
    let mut subs = Vec::new();
    for source in &self.sub_sources {
      let Some(mi) = source.matches(field, ctx, doc)? else {
        return Ok(None);
      };
      subs.push(mi);
    }
    let mut it = combine(
      subs
        .into_iter()
        .map(|mi| IntervalMatches::wrap_matches(mi, doc).into())
        .collect(),
    )?;
    if it.advance(doc)? != doc {
      return Ok(None);
    }
    if it.next_interval()? == NO_MORE_INTERVALS {
      return Ok(None);
    }
    create_matches_iterator(it.into()).map(Some)
  }
}
