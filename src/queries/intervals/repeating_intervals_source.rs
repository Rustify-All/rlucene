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

/// Spans repeated occurrences of one source without minimizing the interval.
/// This ensures that repeated terms in an unordered interval match distinct
/// occurrences of the term.
///
/// The generated iterator specializes [`IntervalIterator::width`] to sum the
/// contributions of individual occurrences, excluding the gaps between them.
/// For a repeated term this counts one position per occurrence. For wider
/// sub-intervals the iterator follows Lucene 10.1's `start - end + 1` formula.
#[derive(Clone)]
pub struct RepeatingIntervalsSource {
  input: Box<IntervalsSourceEnum>,
  child_count: usize,
  name: Option<&'static str>,
}
impl RepeatingIntervalsSource {
  pub(super) fn build(input: IntervalsSourceEnum, child_count: usize) -> IntervalsSourceEnum {
    if child_count == 1 {
      return input;
    }
    debug_assert!(child_count > 0);
    IntervalsSourceEnum::Repeating(Self {
      input: Box::new(input),
      child_count,
      name: None,
    })
  }
  pub(super) fn set_name(&mut self, name: &'static str) {
    self.name = Some(name);
  }
}

impl IntervalsSource for RepeatingIntervalsSource {
  type Iter<LR: LeafReader> = DuplicateIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = DuplicateMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    let Some(input) = self.input.intervals(field, ctx)? else {
      return Ok(None);
    };
    Ok(Some(DuplicateIntervalIterator::new(
      input,
      self.child_count,
    )))
  }

  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    let mut subs = Vec::with_capacity(self.child_count);
    for _ in 0..self.child_count {
      let Some(mi) = self.input.matches(field, ctx, doc)? else {
        return Ok(None);
      };
      subs.push(mi);
    }
    DuplicateMatchesIterator::build(subs)
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    self.input.visit(field, visitor)
  }

  fn min_extent(&self) -> i32 {
    self.input.min_extent()
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::Repeating(self.clone())])
  }
}

impl Hash for RepeatingIntervalsSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.input.hash(state);
    self.child_count.hash(state)
  }
}

impl PartialEq for RepeatingIntervalsSource {
  fn eq(&self, other: &Self) -> bool {
    self.input == other.input && self.child_count == other.child_count
  }
}
impl Eq for RepeatingIntervalsSource {}

impl RepeatingIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    let source = self.input.description()?;
    let mut description = source.clone();
    for _ in 1..self.child_count {
      description.push(',');
      description.push_str(&source);
    }
    Ok(match self.name {
      Some(name) => format!("{name}({description})"),
      None => description,
    })
  }
}

pub struct DuplicateIntervalIterator<P> {
  input: Box<IntervalIteratorEnum<P>>,
  cache: Vec<(i32, i32)>,
  cache_base: usize,
  started: bool,
  exhausted: bool,
}

impl<P> DuplicateIntervalIterator<P> {
  fn new(input: IntervalIteratorEnum<P>, copies: usize) -> Self {
    Self {
      input: Box::new(input),
      cache: vec![(0, 0); copies],
      cache_base: 0,
      started: false,
      exhausted: false,
    }
  }
}

impl<P: PostingsEnum> IntervalIterator for DuplicateIntervalIterator<P> {
  fn start(&self) -> Result<i32> {
    if self.exhausted {
      Ok(NO_MORE_INTERVALS)
    } else {
      Ok(self.cache[self.cache_base].0)
    }
  }

  fn end(&self) -> Result<i32> {
    if self.exhausted {
      Ok(NO_MORE_INTERVALS)
    } else {
      Ok(self.cache[(self.cache_base + self.cache.len() - 1) % self.cache.len()].1)
    }
  }

  fn width(&self) -> Result<i32> {
    let mut width = 0i32;
    for i in 0..self.cache.len() {
      let (start, end) = self.cache[(self.cache_base + i) % self.cache.len()];
      // Lucene 10.1.0 DuplicateIntervalIterator uses start - end + 1 here.
      width = width.wrapping_add(start.wrapping_sub(end).wrapping_add(1));
    }
    Ok(width)
  }

  fn gaps(&self) -> Result<i32> {
    Ok(
      self
        .end()?
        .wrapping_sub(self.start()?)
        .wrapping_add(1)
        .wrapping_sub(self.width()?),
    )
  }

  fn next_interval(&mut self) -> Result<i32> {
    if self.exhausted {
      return Ok(NO_MORE_INTERVALS);
    }
    if !self.started {
      for i in 0..self.cache.len() {
        if self.cache_next_interval(i)? == NO_MORE_INTERVALS {
          return Ok(NO_MORE_INTERVALS);
        }
      }
      self.cache_base = 0;
      self.started = true;
      self.start()
    } else {
      let insert = self.cache_base;
      self.cache_base = (self.cache_base + 1) % self.cache.len();
      self.cache_next_interval(insert)
    }
  }

  fn match_cost(&self) -> f32 {
    self.input.match_cost()
  }
}

impl<P: PostingsEnum> DuplicateIntervalIterator<P> {
  fn cache_next_interval(&mut self, index: usize) -> Result<i32> {
    if self.input.next_interval()? == NO_MORE_INTERVALS {
      self.exhausted = true;
      return Ok(NO_MORE_INTERVALS);
    }
    self.cache[index] = (self.input.start()?, self.input.end()?);
    self.start()
  }
}

impl<P> DuplicateIntervalIterator<P> {
  fn reset(&mut self) {
    self.started = false;
    self.exhausted = false;
    self.cache.fill((-1, -1));
  }
}

impl<P> DocIdSetIteratorExtensions for DuplicateIntervalIterator<P> {}
impl<P> BitSetIteratorAccess for DuplicateIntervalIterator<P> {}

impl<P: PostingsEnum> DocIdSetIterator for DuplicateIntervalIterator<P> {
  fn doc_id(&self) -> i32 {
    self.input.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.reset();
    self.input.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.reset();
    self.input.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.input.cost()
  }
}

impl<P: PostingsEnum> Display for DuplicateIntervalIterator<P> {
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

pub struct DuplicateMatchesIterator<P> {
  subs: Vec<IntervalMatchesIteratorEnum<P>>,
  cached: bool,
}

impl<P: PostingsEnum> DuplicateMatchesIterator<P> {
  pub(super) fn build(mut subs: Vec<IntervalMatchesIteratorEnum<P>>) -> Result<Option<Self>> {
    // Position a separate iterator on each of the first required occurrences.
    for count in (1..=subs.len()).rev() {
      for _ in 0..count {
        if !subs[count - 1].next()? {
          return Ok(None);
        }
      }
    }
    Ok(Some(Self {
      subs,
      cached: false,
    }))
  }

  pub(super) fn sub_matches(&self) -> Result<Option<IntervalSubMatchesIterator<'_, P>>> {
    IntervalSubMatchesIterator::disjunction(
      self
        .subs
        .iter()
        .map(IntervalMatchesIteratorEnum::sub_matches_or_singleton)
        .collect::<Result<_>>()?,
    )
  }
}

impl<P: PostingsEnum> MatchesIterator for DuplicateMatchesIterator<P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    if !self.cached {
      self.cached = true;
      return Ok(true);
    }
    let (last, others) = self
      .subs
      .split_last_mut()
      .ok_or_else(|| LuceneError::illegal_state("repeating matches require a source"))?;
    if !last.next()? {
      return Ok(false);
    }
    for mi in others {
      mi.next()?;
    }
    Ok(true)
  }

  fn start_position(&self) -> Result<i32> {
    self.subs[0].start_position()
  }

  fn end_position(&self) -> Result<i32> {
    self.subs[self.subs.len() - 1].end_position()
  }

  fn start_offset(&self) -> Result<i32> {
    self.subs[0].start_offset()
  }

  fn end_offset(&self) -> Result<i32> {
    self.subs[self.subs.len() - 1].end_offset()
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    self.sub_matches()
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    Err(LuceneError::unsupported_operation(
      "No query for this compound interval",
    ))
  }
}

impl<P: PostingsEnum> IntervalMatchesIterator for DuplicateMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    Ok(
      self
        .end_position()?
        .wrapping_sub(self.start_position()?)
        .wrapping_add(1)
        .wrapping_sub(self.width()?),
    )
  }

  fn width(&self) -> Result<i32> {
    let mut width = 0_i32;
    for mi in &self.subs {
      width = width.wrapping_add(
        mi.end_position()?
          .wrapping_sub(mi.start_position()?)
          .wrapping_add(1),
      );
    }
    Ok(width)
  }
}
