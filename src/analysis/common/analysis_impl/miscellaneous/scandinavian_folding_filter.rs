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
use crate::analysis::common::analysis_impl::util::stemmer_util::StemmerUtil;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Folds `å`, `ä` and `æ` to `a` and `ö` and `ø` to `o`. The digraphs `aa`, `ae`, `ao`, `oe` and
/// `oo` collapse to their first letter. Uppercase initials stay uppercase.
///
/// This lets a plain spelling such as `raksmorgas` match `räksmörgås`, `ræksmørgås` and
/// `raeksmoergaas`. Use
/// [`ScandinavianNormalizationFilter`](super::scandinavian_normalization_filter::ScandinavianNormalizationFilter)
/// to retain the distinctions between `a`, `å` and `æ`.
pub struct ScandinavianFoldingFilter<T> {
  base: TokenFilterBase<T>,
}
impl<T: TokenStream> ScandinavianFoldingFilter<T> {
  /// Wraps the input and folds the current term in place.
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}
impl<T: TokenStream> TokenStream for ScandinavianFoldingFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (mut length, buffer) = att.char_term_buffer_mut()?;
    let mut i = 0;
    while i < length {
      let ch = buffer[i];
      if ch == 'å' || ch == 'ä' || ch == 'æ' {
        buffer[i] = 'a';
      } else if ch == 'Å' || ch == 'Ä' || ch == 'Æ' {
        buffer[i] = 'A';
      } else if ch == 'ø' || ch == 'ö' {
        buffer[i] = 'o';
      } else if ch == 'Ø' || ch == 'Ö' {
        buffer[i] = 'O';
      } else if i + 1 < length {
        // Check the second letter case-insensitively. Deleting it leaves the original case of the
        // first letter intact.
        let next = buffer[i + 1].to_ascii_lowercase();
        if (ch.eq_ignore_ascii_case(&'a') && (next == 'a' || next == 'e' || next == 'o'))
          || (ch.eq_ignore_ascii_case(&'o') && (next == 'e' || next == 'o'))
        {
          length = StemmerUtil::delete(buffer, i + 1, length);
        }
      }
      i += 1;
    }
    att.set_length(length)?;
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
impl<T: TokenStream> TokenFilter for ScandinavianFoldingFilter<T> {}
impl<T: TokenStream> Closeable for ScandinavianFoldingFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
