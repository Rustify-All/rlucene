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

use crate::core::index::bytes_ref::BytesRef;
use crate::core::util::access::ByteSource;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::mem::discriminant;
use std::sync::Arc;

type DecodePayload = dyn Fn(Option<&BytesRef<&[u8]>>) -> Result<f32> + Send + Sync;

/// Computes the score contribution of a payload with a concrete decoder.
#[doc(hidden)]
pub trait PayloadFactorDecoder: 'static {
  fn compute_payload_factor<B: ByteSource>(&self, payload: Option<&BytesRef<B>>) -> Result<f32>;
}

/// The built-in signed-byte decoder used by the float scorer.
#[doc(hidden)]
pub struct FloatPayloadDecoder;

/// The callback used by the custom payload scorer.
#[doc(hidden)]
pub type CustomPayloadDecoder = Arc<DecodePayload>;

/// Converts a payload to a floating-point score for
/// [`PayloadScoreQuery`](super::payload_score_query::PayloadScoreQuery).
///
/// Custom decoders compare and hash by shared instance identity.
#[derive(Clone)]
pub enum PayloadDecoder {
  Float,
  Custom(Arc<DecodePayload>),
}

impl PayloadDecoder {
  /// Interprets the byte at the payload's offset as a signed number and
  /// converts it to a float. An absent payload has a factor of 1.
  pub const FLOAT_DECODER: Self = Self::Float;

  /// Creates a decoder from a function that receives the borrowed payload,
  /// including its backing bytes, offset, and logical length.
  pub fn custom<F>(decoder: F) -> Self
  where
    F: Fn(Option<&BytesRef<&[u8]>>) -> Result<f32> + Send + Sync + 'static,
  {
    Self::Custom(Arc::new(decoder))
  }

  /// Computes a floating-point factor for the given payload.
  pub fn compute_payload_factor<B: ByteSource>(
    &self,
    payload: Option<&BytesRef<B>>,
  ) -> Result<f32> {
    match self {
      Self::Float => FloatPayloadDecoder.compute_payload_factor(payload),
      Self::Custom(decoder) => decoder.compute_payload_factor(payload),
    }
  }
}

impl PayloadFactorDecoder for FloatPayloadDecoder {
  fn compute_payload_factor<B: ByteSource>(&self, payload: Option<&BytesRef<B>>) -> Result<f32> {
    let Some(payload) = payload else {
      return Ok(1.0);
    };
    let bytes = payload.bytes.as_slice();
    let byte = bytes.get(payload.offset).ok_or_else(|| {
      LuceneError::array_index_out_of_bounds(format!(
        "payload offset {} is out of bounds for {} bytes",
        payload.offset,
        bytes.len(),
      ))
    })?;
    Ok(f32::from(*byte as i8))
  }
}

impl PayloadFactorDecoder for CustomPayloadDecoder {
  fn compute_payload_factor<B: ByteSource>(&self, payload: Option<&BytesRef<B>>) -> Result<f32> {
    let payload = payload.map(|payload| BytesRef {
      bytes: payload.bytes.as_slice(),
      offset: payload.offset,
      length: payload.length,
    });
    self(payload.as_ref())
  }
}

impl PartialEq for PayloadDecoder {
  fn eq(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::Float, Self::Float) => true,
      (Self::Custom(decoder), Self::Custom(other_decoder)) => Arc::ptr_eq(decoder, other_decoder),
      _ => false,
    }
  }
}

impl Eq for PayloadDecoder {}

impl Hash for PayloadDecoder {
  fn hash<H: Hasher>(&self, state: &mut H) {
    discriminant(self).hash(state);
    if let Self::Custom(decoder) = self {
      Arc::as_ptr(decoder).cast::<()>().hash(state);
    }
  }
}

impl fmt::Debug for PayloadDecoder {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Float => formatter.write_str("Float"),
      Self::Custom(_) => formatter.write_str("Custom"),
    }
  }
}
