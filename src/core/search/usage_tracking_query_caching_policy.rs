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
use crate::core::search::query::Query;
use crate::core::search::query_caching_policy::QueryCachingPolicy;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::frequency_tracking_ring_buffer::FrequencyTrackingRingBuffer;
use parking_lot::Mutex;
use std::hash::{DefaultHasher, Hash, Hasher};

/// The hash value used to prefill the history before queries are recorded.
const SENTINEL: i32 = i32::MAX;
/// Tracks recent filter usage to decide which results are worth caching.
///
/// This API is experimental.
pub struct UsageTrackingQueryCachingPolicy {
  recently_used_filters: Mutex<FrequencyTrackingRingBuffer>,
}
impl UsageTrackingQueryCachingPolicy {
  /// Tracks the last 256 eligible filter uses.
  pub fn new() -> Result<Self> {
    Self::with_history_size(256)
  }
  /// Tracks up to `history_size` eligible filter uses. The history must have at
  /// least two slots.
  pub fn with_history_size(history_size: usize) -> Result<Self> {
    Ok(Self {
      recently_used_filters: Mutex::new(FrequencyTrackingRingBuffer::new(history_size, SENTINEL)?),
    })
  }
  /// Requires two uses for multi-term queries, their constant-score wrappers
  /// and point ranges. Other eligible Boolean and disjunction-max filters need
  /// four uses, and remaining eligible filters need five.
  pub(crate) fn min_frequency_to_cache(&self, query: &Query) -> i32 {
    if is_costly(query) {
      2
    } else {
      // default: cache after the filter has been seen 5 times
      let mut min_frequency = 5;
      if matches!(query, Query::Boolean(_) | Query::DisjunctionMax(_)) {
        // Cache a compound filter such as A OR B one use earlier than its
        // parts. If the parts are only used together, a cache hit on the
        // compound query can spare us two redundant entries.
        min_frequency -= 1;
      }
      min_frequency
    }
  }
  fn should_never_cache(&self, query: &Query) -> bool {
    match query {
      Query::Term(_) => {
        // We do not bother caching term queries since they are already plenty fast.
        true
      },
      Query::FieldExists(_) => {
        // We do not bother caching FieldExistsQuery queries since they are already plenty fast.
        true
      },
      Query::MatchAllDocs(_) => {
        // MatchAllDocsQuery has an iterator that is faster than what a bit set could do.
        true
      },
      Query::MatchNoDocs(_) => {
        // No-match queries and empty disjunctions are cheap to recognize.
        true
      },
      Query::Boolean(bq) => bq.clauses().is_empty(),
      Query::DisjunctionMax(dmq) => dmq.get_disjuncts().is_empty(),
      _ => false,
    }
  }
  pub(crate) fn frequency(&self, query: &Query) -> i32 {
    debug_assert!(!matches!(query, Query::Boost(_)));
    debug_assert!(!matches!(query, Query::ConstantScore(_)));

    // Keep potentially expensive query hashing outside the history lock.
    let mut hasher = DefaultHasher::new();
    query.hash(&mut hasher);
    let hash_code = hasher.finish();
    let hash_code = (hash_code & 0x7FFF_FFFF) as i32;
    let recently_used_filters = self.recently_used_filters.lock();
    recently_used_filters.frequency(hash_code)
  }
}
impl QueryCachingPolicy for UsageTrackingQueryCachingPolicy {
  fn on_use(&self, query: &Query) {
    debug_assert!(
      !matches!(query, Query::Boost(_)),
      "BoostQuery should not be passed to on_use()"
    );
    debug_assert!(
      !matches!(query, Query::ConstantScore(_)),
      "ConstantScoreQuery should not be passed to on_use()"
    );
    if self.should_never_cache(query) {
      return;
    }

    // Hash before locking so an expensive query cannot block other frequency updates.
    let mut hasher = DefaultHasher::new();
    query.hash(&mut hasher);
    let hash_code = hasher.finish();
    let hash_code = (hash_code & 0x7FFF_FFFF) as i32;

    // Store only the low 31 hash bits so the history retains no queries.
    // A collision, including one with the initial sentinel, can raise the
    // observed frequency and admit a filter earlier than intended.
    let mut recently_used_filters = self.recently_used_filters.lock();
    recently_used_filters.add(hash_code);
  }

  fn should_cache(&self, query: &Query) -> Result<bool> {
    if self.should_never_cache(query) {
      return Ok(false);
    }
    let frequency = self.frequency(query);
    let min_frequency = self.min_frequency_to_cache(query);
    Ok(frequency >= min_frequency)
  }
}
pub(crate) fn is_costly(query: &Query) -> bool {
  // Estimate the cost of building the cached set. The iterator's cost measures traversal.
  matches!(
    query,
    Query::MultiTermQuery(_)
      | Query::MultiTermQueryConstantScoreBlendedWrapper(_)
      | Query::MultiTermQueryConstantScoreWrapper(_)
      | Query::PointRange(_)
  )
}
