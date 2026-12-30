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
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::{ChildScorable, Scorable};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::cell::Cell;
use std::fmt::{Display, Formatter};

/// Wraps a [`Scorable`] so several consumers can share one score calculation.
/// The leaf collector resets its cache when setting the scorer and before each
/// `collect` call. Within that call the first successful score request fills the
/// cache and later requests reuse the value. A hit whose score is never requested
/// incurs no scoring work from this wrapper.
pub struct ScoreCachingWrappingScorer<'a, S> {
  cache: &'a ScoreCachingWrappingScorerCache,
  in_: S,
}

struct ScoreCachingWrappingScorerCache {
  score_is_cached: Cell<bool>,
  cur_score: Cell<f32>,
}

impl ScoreCachingWrappingScorerCache {
  fn new() -> Self {
    Self {
      score_is_cached: Cell::new(false),
      cur_score: Cell::new(0.0),
    }
  }

  fn init(&self) {
    // Invalidate the previous score before exposing the wrapper to the collector.
    self.score_is_cached.set(false);
  }
}

/// Borrows the collector’s cache for this scorer view. The collector controls
/// when to invalidate the cached value.
impl<'a, S> ScoreCachingWrappingScorer<'a, S> {
  fn new_with_cache(in_: S, cache: &'a ScoreCachingWrappingScorerCache) -> Self {
    Self { cache, in_ }
  }
}

impl<S> Scorable for ScoreCachingWrappingScorer<'_, S>
where
  S: Scorable,
{
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    if !self.cache.score_is_cached.get() {
      self.cache.cur_score.set(self.in_.score()?);
      self.cache.score_is_cached.set(true);
    }
    Ok(self.cache.cur_score.get())
  }

  fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
    self.in_.set_min_competitive_score(min_score)
  }

  fn get_children(&mut self) -> Result<Vec<ChildScorable<Self::Child<'_>>>> {
    todo!()
  }

  fn cost(&self) -> Result<i64> {
    Err(LuceneError::unsupported_operation(""))
  }

  #[cfg(test)]
  fn scorable_test_type_name(&self) -> &'static str {
    std::any::type_name::<Self>()
  }
}

impl<S> crate::core::search::scorable::FixedScore for ScoreCachingWrappingScorer<'_, S> {}
pub struct ScoreCachingWrappingLeafCollector<LC> {
  inner: LC,
  cache: ScoreCachingWrappingScorerCache,
}
impl<LC> ScoreCachingWrappingLeafCollector<LC> {
  pub(crate) fn new(base: LC) -> Self {
    Self {
      inner: base,
      cache: ScoreCachingWrappingScorerCache::new(),
    }
  }
}

impl<LC> Display for ScoreCachingWrappingLeafCollector<LC>
where
  LC: Display,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.inner.fmt(f)
  }
}

impl<LC> LeafCollector for ScoreCachingWrappingLeafCollector<LC>
where
  LC: LeafCollector,
{
  type CompetitiveIterator<'a>
    = LC::CompetitiveIterator<'a>
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
    self.cache.init();
    let mut wrapper = ScoreCachingWrappingScorer::new_with_cache(scorer, &self.cache);
    self.inner.set_scorer(&mut wrapper)
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let mut wrapper = ScoreCachingWrappingScorer::new_with_cache(scorer, &self.cache);
    self.cache.init();
    self.inner.collect(doc, &mut wrapper)
  }
  fn competitive_iterator(&mut self) -> Result<Option<Self::CompetitiveIterator<'_>>> {
    self.inner.competitive_iterator()
  }

  fn finish(&mut self) -> Result<()> {
    self.inner.finish()
  }
}
