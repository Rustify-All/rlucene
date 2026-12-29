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

use super::payload_matcher::PayloadMatcher;
use super::span_payload_check_query::{MatchOperation, PayloadType};
use crate::core::index::bytes_ref::BytesRef;
use crate::core::util::access::ByteSource;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::borrow::Cow;
use std::cmp::Ordering;

/// Creates payload matchers for integer, floating-point, and string values.
/// All three types support equality and inequality comparisons.
#[allow(dead_code)] // for quick search
struct PayloadMatcherFactory;

/// Creates a matcher for `SpanPayloadCheckQuery`. The `payload_type` specifies
/// how to decode each [`BytesRef`] as an integer, float, or string. The
/// `operation` tests the payload against the reference for equality (`Eq`),
/// less than (`Lt`), less than or equal (`Lte`), greater than (`Gt`), or
/// greater than or equal (`Gte`).
pub(super) fn create_matcher_for_op_and_type(
  payload_type: PayloadType,
  operation: MatchOperation,
) -> PayloadMatcherEnum {
  // Equality compares bytes directly for every payload type, skipping decoding.
  if operation == MatchOperation::Eq {
    return PayloadMatcherEnum::Eq;
  }
  // Inequality comparisons use the decoder for the requested payload type.
  match payload_type {
    PayloadType::Int => PayloadMatcherEnum::Int(operation),
    PayloadType::Float => PayloadMatcherEnum::Float(operation),
    PayloadType::String => PayloadMatcherEnum::String(operation),
  }
}

/// The concrete matchers used by the payload checker.
pub(super) enum PayloadMatcherEnum {
  Eq,
  String(MatchOperation),
  Int(MatchOperation),
  Float(MatchOperation),
}

impl PayloadMatcher for PayloadMatcherEnum {
  fn compare_payload<S: ByteSource, P: ByteSource>(
    &self,
    source: &BytesRef<S>,
    payload: &BytesRef<P>,
  ) -> Result<bool> {
    match *self {
      Self::Eq => Ok(active_bytes(source)? == active_bytes(payload)?),
      Self::String(operation) => {
        let value = decode_string(payload)?;
        let threshold = decode_string(source)?;
        // Compare strings in UTF-16 code unit order.
        Ok(matches_ordering(
          operation,
          value.encode_utf16().cmp(threshold.encode_utf16()),
        ))
      },
      Self::Int(operation) => {
        let value = decode_int(payload)?;
        let threshold = decode_int(source)?;
        Ok(matches_ordering(operation, value.cmp(&threshold)))
      },
      Self::Float(operation) => {
        let value = decode_float(payload)?;
        let threshold = decode_float(source)?;
        // NaN satisfies no inequality,
        // and positive and negative zero compare equal.
        Ok(
          value
            .partial_cmp(&threshold)
            .is_some_and(|ordering| matches_ordering(operation, ordering)),
        )
      },
    }
  }
}

fn active_bytes<B: ByteSource>(value: &BytesRef<B>) -> Result<&[u8]> {
  let bytes = value.bytes.as_slice();
  CoreHelper::check_from_index_size(value.offset, value.length, bytes.len())?;
  Ok(&bytes[value.offset..value.offset + value.length])
}

fn decode_string<B: ByteSource>(value: &BytesRef<B>) -> Result<Cow<'_, str>> {
  let mut bytes = active_bytes(value)?;
  if let Ok(text) = std::str::from_utf8(bytes) {
    return Ok(Cow::Borrowed(text));
  }

  let mut decoded = String::new();
  while let Some(start) = bytes
    .windows(2)
    .position(|pair| matches!(pair, [0xed, 0xa0..=0xbf]))
  {
    let (prefix, surrogate) = bytes.split_at(start);
    decoded.push_str(&String::from_utf8_lossy(prefix));
    decoded.push(char::REPLACEMENT_CHARACTER);
    let width = match surrogate {
      [_, _, 0x80..=0xbf, ..] => 3,
      _ => 2,
    };
    bytes = &surrogate[width..];
  }

  let suffix = String::from_utf8_lossy(bytes);
  if decoded.is_empty() {
    Ok(suffix)
  } else {
    decoded.push_str(&suffix);
    Ok(Cow::Owned(decoded))
  }
}

fn decode_int<B: ByteSource>(value: &BytesRef<B>) -> Result<i32> {
  let bytes = value.bytes.as_slice();
  let offset = value.offset;
  // Read four bytes from the backing slice at this offset,
  // regardless of the BytesRef's logical length.
  let word = bytes
    .get(offset..)
    .and_then(<[u8]>::first_chunk)
    .ok_or_else(|| {
      LuceneError::array_index_out_of_bounds(format!(
        "size: {} is too large, from_index: {offset}, length: {}",
        BitUtil::INT_BYTES,
        bytes.len(),
      ))
    })?;
  Ok(i32::from_be_bytes(*word))
}

fn decode_float<B: ByteSource>(value: &BytesRef<B>) -> Result<f32> {
  Ok(f32::from_bits(decode_int(value)? as u32))
}

fn matches_ordering(operation: MatchOperation, ordering: Ordering) -> bool {
  match operation {
    MatchOperation::Eq => ordering == Ordering::Equal,
    MatchOperation::Gt => ordering == Ordering::Greater,
    MatchOperation::Gte => ordering != Ordering::Less,
    MatchOperation::Lt => ordering == Ordering::Less,
    MatchOperation::Lte => ordering != Ordering::Greater,
  }
}
