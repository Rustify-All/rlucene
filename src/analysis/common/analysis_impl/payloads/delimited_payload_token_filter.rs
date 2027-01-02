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
use super::payload_encoder::PayloadEncoder;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
/// Separator used by the factory when no delimiter is configured.
pub const DEFAULT_DELIMITER: char = '|';

/// Splits a term at the first delimiter. The prefix becomes the token text and the encoder turns
/// the entire suffix into its payload. With `|` and the UTF-8 identity encoder, `foo|bar` yields
/// `foo` with the three bytes of `bar`. A term without a delimiter loses any incoming payload.
///
/// Use a tokenizer that keeps the prefix, delimiter and payload together.
pub struct DelimitedPayloadTokenFilter<T, E> {
  base: TokenFilterBase<T>,
  delimiter: char,
  encoder: E,
}
impl<T: TokenStream, E: PayloadEncoder> DelimitedPayloadTokenFilter<T, E> {
  /// Wraps `input` with the delimiter and encoder to use for every token.
  pub fn new(mut input: T, delimiter: char, encoder: E) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    att.ensure_payload_attribute();
    Self {
      base: TokenFilterBase::new(input),
      delimiter,
      encoder,
    }
  }
}
impl<T: TokenStream, E: PayloadEncoder> TokenStream for DelimitedPayloadTokenFilter<T, E> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (length, buffer) = att.char_term_buffer()?;
    if let Some(i) = buffer[..length].iter().position(|&ch| ch == self.delimiter) {
      // Encode directly from the original buffer before shortening the term. Any later delimiters
      // belong to the payload.
      let payload = self.encoder.encode_range(buffer, i + 1, length - i - 1)?;
      att.set_payload(Some(payload))?;
      att.set_length(i)?;
      return Ok(true);
    }
    // The term is already complete. Clear any payload supplied by the input.
    att.set_payload(None)?;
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
impl<T: TokenStream, E: PayloadEncoder> TokenFilter for DelimitedPayloadTokenFilter<T, E> {}
impl<T: TokenStream, E: PayloadEncoder> Closeable for DelimitedPayloadTokenFilter<T, E> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
