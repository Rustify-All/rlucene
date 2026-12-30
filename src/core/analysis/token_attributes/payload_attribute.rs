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
use crate::core::index::BytesRef;
use crate::core::util::attribute::Attribute;
/// Optional bytes associated with a token occurrence. For fields that
/// index positions, the postings writer stores nonempty payloads with
/// their positions. Payload-aware queries can use them for scoring.
///
/// Keep payloads small because the cost is incurred per occurrence.
/// Some codecs can store fixed-length payloads more efficiently.
///
/// See [`PostingsEnum`](crate::core::index::postings_enum::PostingsEnum).
pub trait PayloadAttribute: Attribute {
  #[cfg(any(test, debug_assertions))]
  const ATTRIBUTE_NAME: &'static str = NAME;

  /// Returns this token's payload.
  ///
  /// See also: [`Self::set_payload`]
  fn get_payload(&self) -> Option<&BytesRef<Vec<u8>>>;
  /// Sets this token's payload.
  ///
  /// See also: [`Self::get_payload`]
  fn set_payload(&mut self, payload: Option<BytesRef<Vec<u8>>>);
}

pub const NAME: &str = "PayloadAttribute";
