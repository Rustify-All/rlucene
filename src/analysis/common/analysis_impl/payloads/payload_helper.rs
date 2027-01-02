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
use crate::core::util::error::lucene_error::{LuceneError, Result};
/// Reads and writes big-endian `f32` and `i32` payloads. Offsets count bytes. Operations on
/// slices return an error if fewer than four bytes remain at the requested offset.
pub struct PayloadHelper;
impl PayloadHelper {
  /// Returns the four bytes of the floating-point bit pattern, most significant byte first.
  pub fn encode_float(payload: f32) -> [u8; 4] {
    payload.to_be_bytes()
  }
  /// Writes `payload` at `offset` and returns the entire destination slice. Other bytes are
  /// unchanged.
  pub fn encode_float_at(payload: f32, data: &mut [u8], offset: usize) -> Result<&mut [u8]> {
    let dst = data
      .get_mut(offset..offset.saturating_add(4))
      .ok_or_else(|| LuceneError::illegal_argument("float payload exceeds buffer length"))?;
    dst.copy_from_slice(&Self::encode_float(payload));
    Ok(data)
  }
  /// Returns the four bytes of a signed integer, most significant byte first.
  pub fn encode_int(payload: i32) -> [u8; 4] {
    payload.to_be_bytes()
  }
  /// Writes the integer at `offset` and returns the entire destination slice. Other bytes are
  /// unchanged.
  pub fn encode_int_at(payload: i32, data: &mut [u8], offset: usize) -> Result<&mut [u8]> {
    let dst = data
      .get_mut(offset..offset.saturating_add(4))
      .ok_or_else(|| LuceneError::illegal_argument("integer payload exceeds buffer length"))?;
    dst.copy_from_slice(&Self::encode_int(payload));
    Ok(data)
  }
  /// Reads a floating-point value from the first four bytes.
  pub fn decode_float(bytes: &[u8]) -> Result<f32> {
    Self::decode_float_at(bytes, 0)
  }
  /// Decodes the four bytes starting at `offset` as written by [`Self::encode_float_at`].
  pub fn decode_float_at(bytes: &[u8], offset: usize) -> Result<f32> {
    let src = bytes
      .get(offset..)
      .and_then(|s| s.first_chunk::<4>())
      .ok_or_else(|| LuceneError::illegal_argument("float payload exceeds buffer length"))?;
    Ok(f32::from_be_bytes(*src))
  }
  /// Decodes the four bytes starting at `offset` as written by [`Self::encode_int_at`].
  pub fn decode_int(bytes: &[u8], offset: usize) -> Result<i32> {
    let src = bytes
      .get(offset..)
      .and_then(|s| s.first_chunk::<4>())
      .ok_or_else(|| LuceneError::illegal_argument("integer payload exceeds buffer length"))?;
    Ok(i32::from_be_bytes(*src))
  }
}
