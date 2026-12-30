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
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Coordinates the I/O rate across callers sharing a limiter. Merge outputs
/// charge requested bytes and call [`RateLimiter::pause`] once the accumulated
/// count exceeds [`RateLimiter::get_min_pause_check_bytes`].
pub trait RateLimiter: Send + Sync {
  /// Updates the target rate in MiB per second. The rate may change during use.
  fn set_mb_per_sec(&self, mb_per_sec: f64) -> Result<()>;

  /// Returns the current target rate in MiB per second.
  fn get_mb_per_sec(&self) -> f64;

  /// Accounts for `bytes` and waits if necessary to meet the target rate.
  /// Returns the pause duration in nanoseconds. Callers may share a limiter.
  fn pause(&self, bytes: i64) -> Result<i64>;

  /// Returns the byte threshold for the next pause check. The threshold may
  /// change with the rate. Refresh a cached threshold after calling
  /// [`RateLimiter::pause`].
  fn get_min_pause_check_bytes(&self) -> i64;
}

impl<R> RateLimiter for Arc<R>
where
  R: RateLimiter + ?Sized,
{
  fn set_mb_per_sec(&self, mb_per_sec: f64) -> Result<()> {
    (**self).set_mb_per_sec(mb_per_sec)
  }

  fn get_mb_per_sec(&self) -> f64 {
    (**self).get_mb_per_sec()
  }

  fn pause(&self, bytes: i64) -> Result<i64> {
    (**self).pause(bytes)
  }

  fn get_min_pause_check_bytes(&self) -> i64 {
    (**self).get_min_pause_check_bytes()
  }
}

const MIN_PAUSE_CHECK_MSEC: i64 = 5;

/// Simple rate limiter for I/O.
pub struct SimpleRateLimiter {
  mb_per_sec: AtomicU64,
  min_pause_check_bytes: AtomicI64,
  time_origin: Instant,
  last_ns: Mutex<i64>,
}

impl SimpleRateLimiter {
  /// Sets the initial I/O rate in MiB per second.
  pub fn new(mb_per_sec: f64) -> Self {
    let limiter = Self {
      mb_per_sec: AtomicU64::new(0),
      min_pause_check_bytes: AtomicI64::new(0),
      time_origin: Instant::now(),
      last_ns: Mutex::new(1),
    };
    // The setter stores the supplied bits and computes the threshold without
    // validating the rate. It currently always succeeds.
    let _ = limiter.set_mb_per_sec(mb_per_sec);
    limiter
  }
}

impl RateLimiter for SimpleRateLimiter {
  /// Stores the new rate and computes the byte threshold for five milliseconds
  /// of I/O at that rate.
  fn set_mb_per_sec(&self, mb_per_sec: f64) -> Result<()> {
    self
      .mb_per_sec
      .store(mb_per_sec.to_bits(), Ordering::SeqCst);
    let min_pause_check =
      ((MIN_PAUSE_CHECK_MSEC as f64 / 1000.0) * mb_per_sec * 1024.0 * 1024.0) as i64;
    self
      .min_pause_check_bytes
      .store(min_pause_check, Ordering::SeqCst);
    Ok(())
  }

  fn get_min_pause_check_bytes(&self) -> i64 {
    self.min_pause_check_bytes.load(Ordering::SeqCst)
  }

  /// Returns the current rate in MiB per second.
  fn get_mb_per_sec(&self) -> f64 {
    f64::from_bits(self.mb_per_sec.load(Ordering::SeqCst))
  }

  /// Reserves time for `bytes` against a shared deadline, then sleeps outside
  /// the lock until that deadline. Batch more than the minimum byte threshold
  /// between checks to limit scheduling overhead. Returns elapsed nanoseconds
  /// for a wait, or zero when the deadline has already passed.
  fn pause(&self, bytes: i64) -> Result<i64> {
    // Use a signed nanosecond clock to retain saturating conversion and wrapping arithmetic
    // for NaN, negative rates and infinite pause lengths. The clock origin is arbitrary;
    // start at one nanosecond, including on coarse-resolution clocks.
    let start_ns = (self.time_origin.elapsed().as_nanos() as i64).wrapping_add(1);

    let seconds_to_pause = (bytes as f64 / 1024.0 / 1024.0) / self.get_mb_per_sec();

    let target_ns;

    // Hold the lock while both reading and updating last_ns.
    {
      let mut last = self
        .last_ns
        .lock()
        .map_err(|_| LuceneError::illegal_state("rate limiter state lock is poisoned"))?;

      // Reserve this batch’s duration after the last deadline so concurrent
      // callers account for one another’s traffic.
      target_ns = last.wrapping_add((1_000_000_000.0 * seconds_to_pause) as i64);

      if start_ns >= target_ns {
        // The deadline has passed. Start the next interval now so idle time
        // cannot build up credit against the instantaneous rate limit.
        *last = start_ns;
        return Ok(0);
      }

      *last = target_ns;
    }

    let mut cur_ns = start_ns;

    // Sleeping must not consume an unpark token belonging to the caller.
    // Keep checking the remaining duration to preserve the rate-limiting loop.
    loop {
      let pause_ns = target_ns.wrapping_sub(cur_ns);
      if pause_ns > 0 {
        // The OS may round even a nanosecond request up to a scheduling tick.
        // Use the full nanosecond duration so long waits need no narrow conversion.
        thread::sleep(Duration::from_nanos(pause_ns as u64));
        cur_ns = (self.time_origin.elapsed().as_nanos() as i64).wrapping_add(1);
        continue;
      }
      break;
    }

    Ok(cur_ns.wrapping_sub(start_ns))
  }
}
