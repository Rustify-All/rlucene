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
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer::WhitespaceTokenizer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::analysis::util::char_tokenizer::CharTokenizerBase;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Trims leading and trailing whitespace without changing offsets or dropping empty terms.
pub struct TrimFilter<T> {
  base: TokenFilterBase<T>,
}
impl<T: TokenStream> TrimFilter<T> {
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}
impl<T: TokenStream> TokenStream for TrimFilter<T> {
  type Attrs = T::Attrs;
  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.get_attribute_source_mut();
    let (len, buffer) = att.char_term_buffer_mut()?;
    if len == 0 {
      return Ok(true);
    }
    // Use the same Character.isWhitespace rule as WhitespaceTokenizer.
    let mut start = 0;
    while start < len && !WhitespaceTokenizer.is_token_char(&buffer[start]) {
      start += 1;
    }
    let mut end = len;
    while end > start && !WhitespaceTokenizer.is_token_char(&buffer[end - 1]) {
      end -= 1;
    }
    if start > 0 || end < len {
      if start < end {
        if start > 0 {
          buffer.copy_within(start..end, 0);
        }
        att.set_length(end - start)?;
      } else {
        att.set_empty()?;
      }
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
impl<T: TokenStream> TokenFilter for TrimFilter<T> {}
impl<T: TokenStream> Closeable for TrimFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
