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

/// Extends the bounds of each interval from the wrapped iterator.
///
/// Use this to specify gaps in an ordered sequence. For example,
/// `phrase(a, extend(b, 0, 2), c)` matches `a b` followed by two
/// arbitrary terms and then `c`.
///
/// Extending the start by `n` positions clamps it to zero for matches
/// starting before position `n`. An ordered iterator skips those matches
/// when they must follow a preceding interval.
pub struct ExtendedIntervalIterator<P> {
  pub(super) input: Box<IntervalIteratorEnum<P>>,
  before: i32,
  after: i32,
  positioned: bool,
}

impl<P> ExtendedIntervalIterator<P> {
  /// Wraps `input` and extends each interval by `before` positions to the left
  /// and `after` positions to the right.
  pub(super) fn new(input: IntervalIteratorEnum<P>, before: i32, after: i32) -> Self {
    Self {
      input: Box::new(input),
      before,
      after,
      positioned: false,
    }
  }
}

impl<P: PostingsEnum> IntervalIterator for ExtendedIntervalIterator<P> {
  fn start(&self) -> Result<i32> {
    if !self.positioned {
      return Ok(-1);
    }
    let start = self.input.start()?;
    if start == NO_MORE_INTERVALS {
      return Ok(NO_MORE_INTERVALS);
    }
    Ok(start.wrapping_sub(self.before).max(0))
  }

  fn end(&self) -> Result<i32> {
    if !self.positioned {
      return Ok(-1);
    }
    let end = self.input.end()?;
    if end == NO_MORE_INTERVALS {
      return Ok(NO_MORE_INTERVALS);
    }
    let end = end.wrapping_add(self.after);
    if end < 0 || end == NO_MORE_INTERVALS {
      // Overflow would conflict with the exhaustion sentinel.
      Ok(NO_MORE_INTERVALS - 1)
    } else {
      Ok(end)
    }
  }

  fn gaps(&self) -> Result<i32> {
    self.input.gaps()
  }

  fn next_interval(&mut self) -> Result<i32> {
    self.positioned = true;
    self.input.next_interval()?;
    self.start()
  }

  fn match_cost(&self) -> f32 {
    self.input.match_cost()
  }
}

impl<P> DocIdSetIteratorExtensions for ExtendedIntervalIterator<P> {}
impl<P> BitSetIteratorAccess for ExtendedIntervalIterator<P> {}

impl<P: PostingsEnum> DocIdSetIterator for ExtendedIntervalIterator<P> {
  fn doc_id(&self) -> i32 {
    self.input.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.positioned = false;
    self.input.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.positioned = false;
    self.input.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.input.cost()
  }
}

impl<P: PostingsEnum> Display for ExtendedIntervalIterator<P> {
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
