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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
/// Default separator between the term and its frequency.
pub const DEFAULT_DELIMITER: char = '|';
/// Reads a decimal term frequency following the first delimiter. With the default delimiter,
/// `foo|5` becomes `foo` with frequency 5. A token without a delimiter retains its existing
/// frequency.
///
/// Use a tokenizer that leaves the delimiter in the term. To index custom frequencies, configure
/// the field with `IndexOptions::DocsAndFreqs`, without positions or offsets.
pub struct DelimitedTermFrequencyTokenFilter<T> {
  base: TokenFilterBase<T>,
  delimiter: char,
}
impl<T: TokenStream> DelimitedTermFrequencyTokenFilter<T> {
  /// Splits terms at [`DEFAULT_DELIMITER`].
  pub fn new(input: T) -> Self {
    Self::with_delimiter(input, DEFAULT_DELIMITER)
  }
  /// Uses the first occurrence of `delimiter`. The entire suffix must parse as a positive signed
  /// 32-bit integer.
  pub fn with_delimiter(mut input: T, delimiter: char) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::TermFrequency]);
    Self {
      base: TokenFilterBase::new(input),
      delimiter,
    }
  }
}
impl<T: TokenStream> TokenStream for DelimitedTermFrequencyTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (length, buffer) = att.char_term_buffer()?;
    if let Some(i) = buffer[..length].iter().position(|&c| c == self.delimiter) {
      // Truncate before parsing so even a malformed suffix leaves the term shortened.
      att.set_length(i)?;
      let frequency = ArrayUtil::parse_int_default(att.buffer()?, i + 1, length - i - 1)?;
      att.set_term_frequency(frequency)?;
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
impl<T: TokenStream> TokenFilter for DelimitedTermFrequencyTokenFilter<T> {}
impl<T: TokenStream> Closeable for DelimitedTermFrequencyTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
