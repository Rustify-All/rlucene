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
use std::borrow::{Borrow, Cow};

use crate::core::util::automation::automaton::Automaton;
#[cfg(test)]
use crate::core::util::automation::finite_strings_iterator::FiniteStringsIteratorBase;
use crate::core::util::automation::finite_strings_iterator::FiniteStringsIteratorImpl;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ints_ref::IntsRef;
/// Borrows an automaton for bounded path enumeration. [`LimitedFiniteStringsIteratorImpl`] also
/// accepts an owned automaton, which lets a token stream keep its iterator across calls.
pub type LimitedFiniteStringsIterator<'a> = LimitedFiniteStringsIteratorImpl<&'a Automaton>;

/// [`FiniteStringsIteratorImpl`] that limits the number of iterated accepted
/// strings. If more than `limit` strings are accepted, only the first `limit`
/// strings found are returned.
///
/// If the [`Automaton`] has cycles, this iterator may return an error,
/// though this is not guaranteed.
///
/// Be aware that the iteration order is implementation dependent and may change
/// across releases.
#[derive(Debug)]
pub struct LimitedFiniteStringsIteratorImpl<A> {
  /// Maximum number of finite strings to create.
  limit: i32,
  /// Number of generated finite strings.
  count: i32,
  base: FiniteStringsIteratorImpl<A>,
}
impl<A: Borrow<Automaton>> LimitedFiniteStringsIteratorImpl<A> {
  /// Enumerates at most `limit` strings accepted by `automaton`. A limit of
  /// `-1` uses the largest representable count, `i32::MAX`. Other nonpositive
  /// limits return an error.
  pub fn new(automaton: A, limit: i32) -> Result<Self> {
    if limit != -1 && limit <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "limit must be -1 (which means no limit), or > 0; got: {limit}"
      )));
    }

    Ok(Self {
      limit: if limit > 0 { limit } else { i32::MAX },
      count: 0,
      base: FiniteStringsIteratorImpl::new(automaton)?,
    })
  }

  /// Number of paths returned so far. Reaching the limit leaves the underlying iterator in place.
  pub fn size(&self) -> i32 {
    self.count
  }

  /// Returns the next string, or `None` on exhaustion or when the limit is reached.
  #[allow(clippy::should_implement_trait)]
  // std::Iterator cannot return the reused buffer borrowed from self.
  pub fn next(&mut self) -> Result<Option<Cow<'_, IntsRef<Vec<i32>>>>> {
    // Stop before advancing the underlying iterator once the limit is reached.
    if self.count >= self.limit {
      return Ok(None);
    }

    if let Some(result) = self.base.next()? {
      self.count += 1;
      Ok(Some(result))
    } else {
      Ok(None)
    }
  }
}

#[cfg(test)]
impl FiniteStringsIteratorBase for LimitedFiniteStringsIterator<'_> {
  fn next(&mut self) -> Result<Option<Cow<'_, IntsRef<Vec<i32>>>>> {
    LimitedFiniteStringsIterator::next(self)
  }
}
