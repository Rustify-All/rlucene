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
use crate::core::index::BytesRef;
use crate::core::util::error::lucene_error::Result;

/// Encodes the supplied characters as bytes without interpreting their contents. The default
/// encoding is UTF-8.
#[derive(Debug, Clone, Copy, Default)]
pub struct IdentityEncoder<C = Utf8> {
  charset: C,
}

/// Converts characters to owned payload bytes. A closure with the same signature can serve as an
/// encoder.
pub trait Charset {
  /// Encodes exactly the supplied slice, returning an error if conversion fails.
  fn encode_chars(&self, chars: &[char]) -> Result<Vec<u8>>;
}
/// Default character encoding for [`IdentityEncoder`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Utf8;
impl Charset for Utf8 {
  fn encode_chars(&self, chars: &[char]) -> Result<Vec<u8>> {
    Ok(chars.iter().collect::<String>().into_bytes())
  }
}
impl<F: Fn(&[char]) -> Result<Vec<u8>>> Charset for F {
  fn encode_chars(&self, chars: &[char]) -> Result<Vec<u8>> {
    self(chars)
  }
}

impl IdentityEncoder {
  /// Encodes payload text as UTF-8.
  pub fn new() -> Self {
    Self::default()
  }
  /// Uses `charset` to convert each selected character range into payload bytes.
  pub fn with_charset<C: Charset>(charset: C) -> IdentityEncoder<C> {
    IdentityEncoder { charset }
  }
}
impl<C: Charset> PayloadEncoder for IdentityEncoder<C> {
  fn encode_range(
    &self,
    buffer: &[char],
    offset: usize,
    length: usize,
  ) -> Result<BytesRef<Vec<u8>>> {
    let bytes = self.charset.encode_chars(range(buffer, offset, length)?)?;
    Ok(BytesRef::from_bytes(bytes))
  }
}
