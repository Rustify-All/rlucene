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
use crate::core::index::BytesRef;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::error::lucene_error::Result;

/// Parses a decimal `i32` with an optional leading minus sign and writes its four bytes in
/// big-endian order. Invalid digits and overflow return a number-format error.
#[derive(Clone, Copy, Debug, Default)]
pub struct IntegerEncoder;
impl PayloadEncoder for IntegerEncoder {
  fn encode_range(
    &self,
    buffer: &[char],
    offset: usize,
    length: usize,
  ) -> Result<BytesRef<Vec<u8>>> {
    // Check the range before parsing the digits directly from the character buffer.
    range(buffer, offset, length)?;
    let payload = ArrayUtil::parse_int_default(buffer, offset, length)?;
    Ok(BytesRef::from_bytes(
      PayloadHelper::encode_int(payload).to_vec(),
    ))
  }
}
