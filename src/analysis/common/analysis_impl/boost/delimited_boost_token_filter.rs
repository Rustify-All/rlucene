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
use super::super::payloads::float_encoder::parse_float;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Splits a term at the first delimiter and sets its boost from the remaining text. With `|` as
/// the delimiter, `foo|0.7` becomes `foo` with a boost of `0.7`. A term without the delimiter
/// keeps its incoming boost.
///
/// Choose a tokenizer that passes the delimiter and the value through as part of the same token.
pub struct DelimitedBoostTokenFilter<T> {
  base: TokenFilterBase<T>,
  delimiter: char,
}
impl<T: TokenStream> DelimitedBoostTokenFilter<T> {
  /// Wraps `input` and registers the term and boost attributes.
  pub fn new(mut input: T, delimiter: char) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    att.ensure_boost_attribute();
    Self {
      base: TokenFilterBase::new(input),
      delimiter,
    }
  }
}
impl<T: TokenStream> TokenStream for DelimitedBoostTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (length, buffer) = att.char_term_buffer()?;
    if let Some(i) = buffer[..length].iter().position(|&ch| ch == self.delimiter) {
      // Parse the complete suffix before changing either attribute. An invalid boost leaves the
      // term intact.
      let boost = parse_float(&buffer[i + 1..length])?;
      att.set_boost(boost)?;
      att.set_length(i)?;
      return Ok(true);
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
impl<T: TokenStream> TokenFilter for DelimitedBoostTokenFilter<T> {}
impl<T: TokenStream> Closeable for DelimitedBoostTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
