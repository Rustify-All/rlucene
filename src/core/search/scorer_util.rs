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

use crate::core::util::error::lucene_error::Result;
use crate::core::util::priority_queue::{Compare, PriorityQueue};

/// Helpers shared by scorer implementations.
pub(crate) struct ScorerUtil;
impl ScorerUtil {
  /// Estimates the cost of matching at least `m` of `n` optional clauses.
  ///
  /// Order the clauses by increasing cost. A match either includes the cheapest
  /// clause and at least `m - 1` others, or excludes it and matches at least `m`
  /// of the remaining clauses. Estimate the first branch by its cheapest iterator
  /// and add the second branch’s cost. Repeating this decomposition gives the
  /// sum of the `n - m + 1` lowest costs. When all clauses are required, this is
  /// just the minimum. With at most one required match, all costs contribute.
  pub fn cost_with_min_should_match<I>(
    costs: I,
    num_scorers: usize,
    min_should_match: usize,
  ) -> Result<i64>
  where
    I: IntoIterator<Item = i64>,
  {
    let k = num_scorers - min_should_match + 1;
    if k == 1 {
      return Ok(costs.into_iter().min().unwrap_or(0));
    }
    let costs = costs.into_iter();
    // No selection is needed when every cost is guaranteed to fit. Retain
    // the queue for unbounded iterators and preserve its capacity validation.
    if min_should_match <= 1
      && k < i32::MAX as usize
      && costs.size_hint().1.is_some_and(|len| len <= k)
    {
      return Ok(costs.sum());
    }
    let mut pq = PriorityQueue::new(k, MaxCostCmp)?;
    for c in costs {
      let _ = pq.insert_with_overflow(c)?;
    }
    let mut sum = 0;
    for v in pq.iter() {
      sum += v;
    }
    Ok(sum)
  }
}
struct MaxCostCmp;
impl Compare<i64> for MaxCostCmp {
  fn less_than(&self, a: &i64, b: &i64) -> Result<bool> {
    Ok(a > b)
  }
}
