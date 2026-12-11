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

use super::payload_function::PayloadFunction;

/// Returns the maximum collected payload score, or 1 if there are no
/// payloads on the document. This function is thread safe and reusable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MaxPayloadFunction;

impl PayloadFunction for MaxPayloadFunction {
  fn current_score(
    &self,
    _doc_id: i32,
    _field: &str,
    _start: i32,
    _end: i32,
    num_payloads_seen: i32,
    current_score: f32,
    current_payload_score: f32,
  ) -> f32 {
    if num_payloads_seen == 0 || current_payload_score.is_nan() {
      return current_payload_score;
    }
    // Java's Math.max propagates NaN and treats negative zero as smaller.
    if current_payload_score == 0.0
      && current_score == 0.0
      && current_payload_score.is_sign_negative()
    {
      return current_score;
    }
    if current_payload_score >= current_score {
      current_payload_score
    } else {
      current_score
    }
  }

  fn doc_score(
    &self,
    _doc_id: i32,
    _field: &str,
    num_payloads_seen: i32,
    payload_score: f32,
  ) -> f32 {
    if num_payloads_seen > 0 {
      payload_score
    } else {
      1.0
    }
  }
}
