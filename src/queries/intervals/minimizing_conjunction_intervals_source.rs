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
pub(super) struct MinimizingConjunctionIntervalsSource {
  pub(super) sub_sources: Vec<IntervalsSourceEnum>,
}

impl MinimizingConjunctionIntervalsSource {
  pub(super) fn new(sub_sources: Vec<IntervalsSourceEnum>) -> Self {
    debug_assert!(sub_sources.len() > 1);
    Self { sub_sources }
  }

  pub(super) fn intervals<LR: LeafReader, F, I>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    combine: F,
  ) -> Result<Option<I>>
  where
    F: FnOnce(Vec<IntervalIteratorEnum<LRPosting<LR>>>, MatchCallback) -> Result<I>,
    I: IntervalIterator,
  {
    let mut sub_intervals = Vec::new();
    for source in &self.sub_sources {
      let Some(it) = source.intervals(field, ctx)? else {
        return Ok(None);
      };
      sub_intervals.push(it);
    }
    combine(sub_intervals, MatchCallback::NoOp).map(Some)
  }

  pub(super) fn matches<LR: LeafReader, F, I>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
    combine: F,
  ) -> Result<Option<ConjunctionMatchesIterator<LRPosting<LR>>>>
  where
    F: FnOnce(Vec<IntervalIteratorEnum<LRPosting<LR>>>, MatchCallback) -> Result<I>,
    I: IntervalIterator + Into<IntervalIteratorEnum<LRPosting<LR>>>,
  {
    let mut subs = Vec::new();
    for source in &self.sub_sources {
      let Some(mi) = source.matches(field, ctx, doc)? else {
        return Ok(None);
      };
      subs.push(CachingMatchesIterator::new(mi));
    }
    let mut it = combine(
      subs
        .into_iter()
        .map(|mi| IntervalMatches::wrap_matches(mi, doc).into())
        .collect(),
      Self::cache_iterators(),
    )?;
    if it.advance(doc)? != doc {
      return Ok(None);
    }
    if it.next_interval()? == NO_MORE_INTERVALS {
      return Ok(None);
    }
    Ok(Some(ConjunctionMatchesIterator::new(it.into(), false)))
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

  pub(super) fn cache_iterators() -> MatchCallback {
    MatchCallback::Cache
  }
}

// Pass the owned child cursors at the moment a matching interval is found,
// before the minimization loop advances any child again.
pub(super) enum MatchCallback {
  NoOp,
  Cache,
}

impl MatchCallback {
  /// Called when the parent iterator has found a match.
  pub(super) fn on_match<P: PostingsEnum>(
    &self,
    subs: &mut [IntervalIteratorEnum<P>],
  ) -> Result<()> {
    if let Self::Cache = self {
      for sub in subs {
        let IntervalIteratorEnum::Wrapped(it) = sub else {
          return Err(LuceneError::illegal_state(
            "minimizing matches require wrapped child cursors",
          ));
        };
        it.cache()?;
      }
    }
    Ok(())
  }
}
