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
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use crate::core::index::merge_policy::OneMergeProgress;
use crate::core::index::merge_policy::PauseReason;
use crate::core::store::rate_limiter::RateLimiter;
use crate::core::util::error::lucene_error::{LuceneError, Result};

const MIN_PAUSE_CHECK_MSEC: i64 = 25;

const MIN_PAUSE_NS: i64 = 2_000_000; // 2 milliseconds in nanoseconds.
const MAX_PAUSE_NS: i64 = 250_000_000; // 250 milliseconds in nanoseconds.

/// A per-merge [`RateLimiter`] that lets the scheduler control write throughput.
/// It shares the merge’s cancellation and pause accounting. This is an internal API.
pub struct MergeRateLimiter {
  mb_per_sec: AtomicU64, // `f64` bits
  min_pause_check_bytes: AtomicI64,
  last_ns: AtomicI64,
  total_bytes_written: AtomicI64,
  merge_progress: Arc<OneMergeProgress>,
}

impl MergeRateLimiter {
  /// Creates a limiter sharing the supplied merge progress tracker.
  pub fn new(merge_progress: Arc<OneMergeProgress>) -> Self {
    // Start without a rate limit and use the setter to initialize the byte threshold.
    let limiter = Self {
      mb_per_sec: AtomicU64::new(0),
      min_pause_check_bytes: AtomicI64::new(0),
      last_ns: AtomicI64::new(0),
      total_bytes_written: AtomicI64::new(0),
      merge_progress,
    };
    // Positive infinity is accepted as an unlimited rate.
    let _ = limiter.set_mb_per_sec(f64::INFINITY);
    limiter
  }

  /// Returns the sum of byte counts reported to `pause`, including a call that later aborts.
  pub fn get_total_bytes_written(&self) -> i64 {
    self.total_bytes_written.load(Ordering::SeqCst)
  }

  /// Returns the cumulative nanoseconds charged to stops at a zero rate.
  pub fn get_total_stopped_ns(&self) -> Result<u64> {
    self
      .merge_progress
      .get_pause_times()
      .get(&PauseReason::Stopped)
      .copied()
      .ok_or_else(|| LuceneError::illegal_state("Stopped pause time not found"))
  }

  /// Returns the cumulative nanoseconds charged to throughput throttling.
  pub fn get_total_paused_ns(&self) -> Result<u64> {
    self
      .merge_progress
      .get_pause_times()
      .get(&PauseReason::Paused)
      .copied()
      .ok_or_else(|| LuceneError::illegal_state("Paused pause time not found"))
  }

  /// Returns true if the merge associated with this limiter has been aborted.
  pub fn is_aborted(&self) -> bool {
    self.merge_progress.is_aborted()
  }

  /// Returns the number of nanoseconds spent in a paused state or `-1` if no pause was
  /// applied. If the thread needs pausing, this method delegates to the linked [`OneMergeProgress`].
  fn maybe_pause(&self, bytes: i64) -> Result<i64> {
    // Check cancellation before deciding how long to pause.
    if self.merge_progress.is_aborted() {
      return Err(LuceneError::merge_abort("Merge aborted."));
    }

    let rate = self.get_mb_per_sec(); // Save the rate for comparison after wakeups.
    let seconds_to_pause = (bytes as f64 / 1024.0 / 1024.0) / rate;

    let cur_pause_ns = AtomicI64::new(0);

    // Atomically update the shared time reference. Each intra-merge worker waits
    // independently, so this call can pause only the current worker.
    self
      .last_ns
      .update(Ordering::SeqCst, Ordering::SeqCst, |last| {
        let cur_ns = nano_time();

        // Add the time budget for these bytes to the last accepted timestamp.
        // This measures the instantaneous rate without averaging earlier idle periods.
        let target_ns = last.wrapping_add((1_000_000_000_f64 * seconds_to_pause) as i64);
        let cur_pause = target_ns.wrapping_sub(cur_ns);

        // Skip pauses of two milliseconds or less.
        if cur_pause <= MIN_PAUSE_NS {
          // Start the next interval at the current time so idle time earns no credit.
          cur_pause_ns.store(0, Ordering::SeqCst);
          cur_ns
        } else {
          cur_pause_ns.store(cur_pause, Ordering::SeqCst);
          last
        }
      });

    let cur_pause_ns_val = cur_pause_ns.load(Ordering::SeqCst);
    if cur_pause_ns_val == 0 {
      return Ok(-1);
    }

    let mut cur_pause_ns_val = cur_pause_ns_val;
    // Cap each wait at 250 ms. The caller checks the rate and cancellation again
    // before waiting for any remaining time.
    if cur_pause_ns_val > MAX_PAUSE_NS {
      cur_pause_ns_val = MAX_PAUSE_NS;
    }

    let start = nano_time();
    self.merge_progress.pause_nanos(
      cur_pause_ns_val as u64,
      if rate == 0.0 {
        PauseReason::Stopped
      } else {
        PauseReason::Paused
      },
      || rate == self.get_mb_per_sec(),
    );
    Ok(nano_time() - start)
  }
}

impl RateLimiter for MergeRateLimiter {
  fn set_mb_per_sec(&self, mb_per_sec: f64) -> Result<()> {
    // A zero rate stops progress until the rate changes or the merge is aborted.
    if mb_per_sec < 0.0 {
      return Err(LuceneError::illegal_argument(format!(
        "mbPerSec must be positive; got: {}",
        mb_per_sec
      )));
    }

    // Publish the rate and the derived pause threshold in separate atomic stores before waking
    // the merge.
    self
      .mb_per_sec
      .store(mb_per_sec.to_bits(), Ordering::SeqCst);

    // The threshold represents 25 ms of writes, capped at 1 MiB. The conversion
    // from an unlimited rate saturates at `i64::MAX` before applying the cap.
    let min_check = ((MIN_PAUSE_CHECK_MSEC as f64 / 1000.0) * mb_per_sec * 1024.0 * 1024.0) as i64;
    self
      .min_pause_check_bytes
      .store(min_check.min(1024 * 1024), Ordering::SeqCst);

    self.merge_progress.wakeup();
    Ok(())
  }

  fn get_mb_per_sec(&self) -> f64 {
    f64::from_bits(self.mb_per_sec.load(Ordering::SeqCst))
  }

  fn pause(&self, bytes: i64) -> Result<i64> {
    self.total_bytes_written.fetch_add(bytes, Ordering::SeqCst);

    // Retry after each bounded wait or rate change without counting the bytes again.
    let mut paused: i64 = 0;
    loop {
      match self.maybe_pause(bytes) {
        Ok(delta) if delta >= 0 => {
          // Accumulate the actual wait time and check the budget again.
          paused += delta;
        },
        Ok(_) => {
          // The negative sentinel means no further pause is needed.
          return Ok(paused);
        },
        Err(e) => {
          return Err(e);
        },
      }
    }
  }

  fn get_min_pause_check_bytes(&self) -> i64 {
    self.min_pause_check_bytes.load(Ordering::SeqCst)
  }
}

/// Returns monotonic nanoseconds elapsed since the first call.
fn nano_time() -> i64 {
  static BASE: OnceLock<Instant> = OnceLock::new();
  let base = BASE.get_or_init(Instant::now);
  base.elapsed().as_nanos() as i64
}
