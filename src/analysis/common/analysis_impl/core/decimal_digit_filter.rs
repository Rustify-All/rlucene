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
use crate::core::analysis::character::Character;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
/// Folds Unicode decimal digits to their ASCII equivalents.
pub struct DecimalDigitFilter<TS> {
  pub(crate) token_filter_base: TokenFilterBase<TS>,
}
impl<TS: TokenStream> DecimalDigitFilter<TS> {
  /// Creates a filter that normalizes decimal digits in place.
  ///
  /// # Parameters
  ///
  /// - `input` is the [`TokenStream`] to filter.
  pub fn new(mut input: TS) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    let token_filter_base = TokenFilterBase::new(input);
    Self { token_filter_base }
  }
}

impl<TS> Closeable for DecimalDigitFilter<TS>
where
  TS: TokenStream,
{
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}

impl<TS> TokenStream for DecimalDigitFilter<TS>
where
  TS: TokenStream,
{
  type Attrs = TS::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      let (length, buffer) = self.get_attribute_source_mut().char_term_buffer_mut()?;
      for ch in &mut buffer[..length] {
        // Look for digits outside of Basic Latin.
        if !ch.is_ascii() && Character::is_digit(*ch) {
          // A Rust char holds one scalar even for a supplementary digit.
          *ch = char::from(b'0' + Character::get_numeric_value(*ch));
        }
      }
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn end(&mut self) -> Result<()> {
    self.token_filter_base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.token_filter_base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.token_filter_base.input.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.token_filter_base.input.get_attribute_source_mut()
  }
}

impl<TS> TokenFilter for DecimalDigitFilter<TS> where TS: TokenStream {}
