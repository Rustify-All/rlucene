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
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Truncates non-keyword terms to a prefix measured in UTF-16 code units.
pub struct TruncateTokenFilter<T> {
  base: TokenFilterBase<T>,
  length: usize,
  has_keyword: bool,
}
impl<T: TokenStream> TruncateTokenFilter<T> {
  pub fn new(input: T, length: i32) -> Result<Self> {
    if length < 1 {
      return Err(LuceneError::illegal_argument(format!(
        "length parameter must be a positive number: {length}"
      )));
    }
    Ok(Self::with_length(input, length as usize))
  }

  pub(super) fn with_length(mut input: T, length: usize) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    att.ensure_keyword_attribute();
    let has_keyword = att.has_attribute(AttributeKey::Keyword);
    Self {
      base: TokenFilterBase::new(input),
      length,
      has_keyword,
    }
  }
}
impl<T: TokenStream> TokenStream for TruncateTokenFilter<T> {
  type Attrs = T::Attrs;
  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    if self.has_keyword && att.is_keyword()? {
      return Ok(true);
    }
    let len = att.length()?;
    if len <= self.length / 2 {
      return Ok(true);
    }
    let mut remaining = self.length;
    let buffer = att.buffer_mut()?;
    let mut end = 0;
    while end < len && remaining > 0 {
      let units = buffer[end].len_utf16();
      if units > remaining {
        // Lucene encodes a split high surrogate as U+FFFD in the indexed term.
        buffer[end] = char::REPLACEMENT_CHARACTER;
        end += 1;
        break;
      }
      remaining -= units;
      end += 1;
    }
    if end < len {
      att.set_length(end)?;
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
impl<T: TokenStream> TokenFilter for TruncateTokenFilter<T> {}
impl<T: TokenStream> Closeable for TruncateTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
