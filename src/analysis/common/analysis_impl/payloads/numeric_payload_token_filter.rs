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
use super::payload_helper::PayloadHelper;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::index::BytesRef;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Sets a numeric payload on tokens whose type exactly matches the configured string. All tokens
/// pass through, and other types keep their existing payloads.
pub struct NumericPayloadTokenFilter<T> {
  base: TokenFilterBase<T>,
  type_match: String,
  the_payload: BytesRef<Vec<u8>>,
}
impl<T: TokenStream> NumericPayloadTokenFilter<T> {
  /// Encodes `payload` once as a big-endian `f32`. Each matching token receives a copy of those
  /// bytes.
  pub fn new(mut input: T, payload: f32, type_match: String) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_payload_attribute();
    att.ensure_packed_token_attributes(&[AttributeKey::Type]);
    Self {
      base: TokenFilterBase::new(input),
      type_match,
      the_payload: BytesRef::from_bytes(PayloadHelper::encode_float(payload).to_vec()),
    }
  }
}
impl<T: TokenStream> TokenStream for NumericPayloadTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    if att.type_()? == self.type_match {
      att.set_payload(Some(self.the_payload.clone()))?;
    }
    Ok(true)
  }
  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for NumericPayloadTokenFilter<T> {}
impl<T: TokenStream> Closeable for NumericPayloadTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
