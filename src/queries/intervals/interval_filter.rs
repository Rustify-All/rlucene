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

/// Wraps an [`IntervalIterator`] and passes through the intervals for which
/// the filter's `accept` method returns `true`.
pub(super) struct IntervalFilter<P> {
  pub(super) input: Box<IntervalIteratorEnum<P>>,
}

impl<P> IntervalFilter<P> {
  /// Creates a filter over `input`.
  pub(super) fn new(input: IntervalIteratorEnum<P>) -> Self {
    Self {
      input: Box::new(input),
    }
  }
}

// Generate the shared traversal methods. Each concrete iterator supplies
// accept(), returning true to pass the current interval on.
macro_rules! impl_interval_filter {
  ($iterator:ident) => {
    impl<P> DocIdSetIteratorExtensions for $iterator<P> {}
    impl<P> BitSetIteratorAccess for $iterator<P> {}

    impl<P: PostingsEnum> DocIdSetIterator for $iterator<P> {
      fn doc_id(&self) -> i32 {
        self.base.input.doc_id()
      }

      fn next_doc(&mut self) -> Result<i32> {
        self.base.input.next_doc()
      }

      fn advance(&mut self, target: i32) -> Result<i32> {
        self.base.input.advance(target)
      }

      fn cost(&self) -> Result<i64> {
        self.base.input.cost()
      }
    }

    impl<P: PostingsEnum> IntervalIterator for $iterator<P> {
      fn start(&self) -> Result<i32> {
        self.base.input.start()
      }

      fn end(&self) -> Result<i32> {
        self.base.input.end()
      }

      fn gaps(&self) -> Result<i32> {
        self.base.input.gaps()
      }

      fn match_cost(&self) -> f32 {
        self.base.input.match_cost()
      }

      fn next_interval(&mut self) -> Result<i32> {
        loop {
          let next = self.base.input.next_interval()?;
          if next == NO_MORE_INTERVALS || self.accept()? {
            return Ok(next);
          }
        }
      }
    }

    impl<P: PostingsEnum> std::fmt::Display for $iterator<P> {
      fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
          f,
          "{}:[{}->{}]",
          self.doc_id(),
          self.start().map_err(|_| std::fmt::Error)?,
          self.end().map_err(|_| std::fmt::Error)?
        )
      }
    }
  };
}

pub(super) use impl_interval_filter;
