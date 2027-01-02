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
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Encodes the part of a token following a payload delimiter.
pub trait PayloadEncoder {
  fn encode(&self, buffer: &[char]) -> Result<BytesRef<Vec<u8>>> {
    self.encode_range(buffer, 0, buffer.len())
  }
  fn encode_range(
    &self,
    buffer: &[char],
    offset: usize,
    length: usize,
  ) -> Result<BytesRef<Vec<u8>>>;
}

pub(super) fn range(buffer: &[char], offset: usize, length: usize) -> Result<&[char]> {
  buffer
    .get(offset..offset.saturating_add(length))
    .ok_or_else(|| LuceneError::illegal_argument("payload range exceeds buffer length"))
}
