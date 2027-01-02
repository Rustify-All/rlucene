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
use super::date_recognizer_filter_factory::DateRecognizerFilterFactory;
use crate::core::analysis::filtering_token_filter::{
  FilteringTokenFilter, delegate_filtering_token_filter,
};
use crate::core::analysis::token_filter::TokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use regex::Regex;

/// Keeps terms matching a date expression, preserving their text, type and positions. The default
/// expression recognizes a date at the start of a token and allows trailing text.
pub struct DateRecognizerFilter<T: TokenStream> {
  base: FilteringTokenFilter<T>,
  date_format: Regex,
  term: String,
}

impl<T: TokenStream> DateRecognizerFilter<T> {
  /// Type name for a date. Filtering leaves the original type attribute intact.
  pub const DATE_TYPE: &'static str = "date";

  /// Uses the default English date format.
  pub fn new(input: T) -> Result<Self> {
    Ok(Self::with_date_format(
      input,
      DateRecognizerFilterFactory::get_data_format("en", None)?,
    ))
  }

  /// Uses the supplied regular expression as the acceptance test. Anchor the expression to
  /// require a match at the beginning of the term.
  pub fn with_date_format(input: T, date_format: Regex) -> Self {
    let mut base = FilteringTokenFilter::new(input);
    base
      .input_mut()
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base,
      date_format,
      term: String::new(),
    }
  }

  #[inline]
  fn accept(att: &T::Attrs, date_format: &Regex, term: &mut String) -> Result<bool> {
    // Reuse the UTF-8 buffer for each token. Only the match is needed, so there is no calendar
    // conversion.
    let (length, buffer) = att.char_term_buffer()?;
    term.clear();
    term.extend(&buffer[..length]);
    Ok(date_format.is_match(term))
  }
}

impl<T: TokenStream> TokenStream for DateRecognizerFilter<T> {
  type Attrs = T::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    self
      .base
      .increment_token(|att| Self::accept(att, &self.date_format, &mut self.term))
  }

  delegate_filtering_token_filter!(base);
}

impl<T: TokenStream> TokenFilter for DateRecognizerFilter<T> {}

impl<T: TokenStream> Closeable for DateRecognizerFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
