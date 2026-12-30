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

use crate::core::index::query_timeout::QueryTimeout;
use crate::core::search::bulk_scorer::BulkScorer;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};

// Check for timeouts between chunks to avoid a check on every scored document.
pub(crate) const INTERVAL: i32 = 100;
/// Checks the timeout before delegating each range of document IDs. A request
/// to exit returns a [`TimeExceededError`](crate::core::util::error::TimeExceededError)
/// from scoring. A range already in progress runs until the delegate returns.
pub struct TimeLimitingBulkScorer<'a, BS, QT> {
  in_: BS,
  query_timeout: &'a QT,
}
impl<'a, BS, QT> TimeLimitingBulkScorer<'a, BS, QT> {
  /// Wraps the bulk scorer `in_` and checks `query_timeout` before each scoring
  /// interval. If the timeout requests an exit, scoring returns a
  /// [`TimeExceededError`](crate::core::util::error::TimeExceededError).
  pub fn new(in_: BS, query_timeout: &'a QT) -> Self {
    Self { in_, query_timeout }
  }
}
impl<BS, QT> BulkScorer for TimeLimitingBulkScorer<'_, BS, QT>
where
  BS: BulkScorer,
  QT: QueryTimeout,
{
  fn score<CLC: crate::core::search::leaf_collector::LeafCollector, AB: Bits + ?Sized>(
    &mut self,
    collector: &mut CLC,
    accept_docs: Option<&AB>,
    mut min: i32,
    max: i32,
  ) -> Result<i32> {
    let mut interval = INTERVAL;
    while min < max {
      let new_max = ((min as i64 + interval as i64).min(max as i64)) as i32;
      let new_interval = interval + (interval >> 1); // Grow the next interval by half, rounded down.
      // If unchecked arithmetic wraps, retain the previous interval.
      // With overflow checks enabled the addition itself can panic.
      if interval < new_interval {
        interval = new_interval;
      }

      if self.query_timeout.should_exit() {
        return Err(LuceneError::time_exceeded(""));
      }

      min = self.in_.score(collector, accept_docs, min, new_max)?; // Delegate this chunk to the wrapped scorer.
    }
    Ok(min)
  }

  fn cost(&mut self) -> Result<i64> {
    self.in_.cost()
  }
}
