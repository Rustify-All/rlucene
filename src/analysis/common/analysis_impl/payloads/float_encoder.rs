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
use super::payload_encoder::{PayloadEncoder, range};
use super::payload_helper::PayloadHelper;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::index::BytesRef;
use crate::core::util::error::lucene_error::Result;
use smallvec::SmallVec;

/// Parses a floating-point suffix and stores the four bytes of the resulting `f32` in big-endian
/// order. Decimal and hexadecimal floating-point literals are accepted.
#[derive(Clone, Copy, Debug, Default)]
pub struct FloatEncoder;

impl PayloadEncoder for FloatEncoder {
  fn encode_range(
    &self,
    buffer: &[char],
    offset: usize,
    length: usize,
  ) -> Result<BytesRef<Vec<u8>>> {
    let payload = parse_float(range(buffer, offset, length)?)?;
    Ok(BytesRef::from_bytes(
      PayloadHelper::encode_float(payload).to_vec(),
    ))
  }
}

// Boosts and payloads use the same parser as factory arguments. Build the UTF-8 input inline for
// suffixes of up to 32 bytes and grow the buffer for longer values.
pub(crate) fn parse_float(chars: &[char]) -> Result<f32> {
  let mut bytes = SmallVec::<u8, 32>::new();
  for &ch in chars {
    if ch.is_ascii() {
      bytes.push(ch as u8);
    } else {
      bytes.extend(ch.encode_utf8(&mut [0; 4]).as_bytes());
    }
  }
  AbstractAnalysisFactory::parse_float(std::str::from_utf8(&bytes)?)
}
