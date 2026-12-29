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
use crate::queries::span::spans::Spans;

/// Wrapper used in [`SpanDisiPriorityQueue`](super::span_disi_priority_queue::SpanDisiPriorityQueue).
///
/// This is an internal API.
pub(crate) struct SpanDisiWrapper<S> {
  pub(crate) cost: i64,
  /// The current document ID used for comparison.
  pub(crate) doc: i32,
  /// Index of the next entry in the list built by
  /// [`top_list`](super::span_disi_priority_queue::SpanDisiPriorityQueue::top_list).
  pub(crate) next: Option<usize>,
  /// Whether the iterator provides a two-phase view. The disjunction reads
  /// the match cost from that view and counts zero for exact iterators.
  pub(crate) has_two_phase: bool,
  /// The owned span provides the iterator and any two-phase view. When two-phase
  /// iteration is unavailable, the iterator itself serves as the approximation.
  pub(crate) spans: S,
  /// Last document of the approximation that did match.
  pub(crate) last_approx_match_doc: i32,
  /// Last document of the approximation that did not match.
  pub(crate) last_approx_non_match_doc: i32,
}

impl<S: Spans> SpanDisiWrapper<S> {
  pub(crate) fn new(mut spans: S) -> Result<Self> {
    let cost = spans.cost()?;
    let doc = -1;
    let has_two_phase = spans.as_two_phase_iterator().is_some();
    Ok(Self {
      cost,
      doc,
      next: None,
      has_two_phase,
      spans,
      last_approx_match_doc: -2,
      last_approx_non_match_doc: -2,
    })
  }
}
