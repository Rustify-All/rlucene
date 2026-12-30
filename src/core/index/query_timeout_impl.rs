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
use std::time::{Duration, Instant};

/// A [`QueryTimeout`] that requests a stop when a check observes an expired
/// monotonic deadline.
pub struct QueryTimeoutImpl {
  /// The deadline, or `None` when timeouts are disabled.
  timeout_at: Option<Instant>,
}

impl QueryTimeoutImpl {
  /// Sets a deadline `time_allowed` milliseconds from now. Negative values and
  /// `i64::MAX` disable the timeout. Zero sets the deadline to the current instant.
  pub fn new(mut time_allowed: i64) -> Self {
    if time_allowed < 0 {
      time_allowed = i64::MAX;
    }

    let duration = if time_allowed == i64::MAX {
      None
    } else {
      Some(Duration::from_millis(time_allowed as u64))
    };

    let timeout_at = duration.map(|d| Instant::now() + d);
    Self { timeout_at }
  }

  /// Returns the deadline for comparison with `Instant::now()`, or `None` if disabled.
  pub fn get_timeout_at(&self) -> Option<Instant> {
    self.timeout_at
  }

  /// Clears the deadline so subsequent checks no longer request a stop.
  pub fn reset(&mut self) {
    self.timeout_at = None;
  }
}

impl std::fmt::Display for QueryTimeoutImpl {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "timeout_at: {:?} (Instant::now(): {:?})",
      self.timeout_at,
      Instant::now()
    )
  }
}

impl QueryTimeout for QueryTimeoutImpl {
  /// Returns `true` only when a deadline is set and the current instant is strictly
  /// later than that deadline.
  fn should_exit(&self) -> bool {
    if let Some(timeout_at) = self.timeout_at {
      Instant::now() > timeout_at
    } else {
      false
    }
  }
}
