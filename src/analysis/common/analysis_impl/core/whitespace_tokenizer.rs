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
use crate::core::analysis::token_stream::default_attribute;
use crate::core::analysis::util::char_tokenizer::{CharTokenizer, CharTokenizerBase};
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;

/// Splits text at whitespace. Consecutive non-whitespace characters form
/// tokens. Long runs are split after the first character that brings a
/// token to or past the configured length in UTF-16 code units. A
/// supplementary character can take it one unit past this threshold.
/// The separator set matches Lucene's `Character.isWhitespace` rule.
/// It includes the control characters U+001C through U+001F and excludes
/// U+0085, non-breaking space (U+00A0), figure space (U+2007) and narrow
/// non-breaking space (U+202F). These differences matter when comparing
/// the result with `char::is_whitespace` or Unicode whitespace tokenization.
pub struct WhitespaceTokenizer;
impl WhitespaceTokenizer {
  /// Constructs a new [`WhitespaceTokenizer`].
  pub fn new() -> Result<CharTokenizer<WhitespaceTokenizer>> {
    CharTokenizer::new(WhitespaceTokenizer)
  }
  /// Constructs a [`WhitespaceTokenizer`] using `att` as the tokenizer's [`Attributes`].
  pub fn with_att(att: Attributes) -> Result<CharTokenizer<WhitespaceTokenizer>> {
    CharTokenizer::with_att(att, WhitespaceTokenizer)
  }
  /// Constructs a new [`WhitespaceTokenizer`] using a given maximum token length.
  ///
  /// # Arguments
  ///
  /// * `max_token_len` — token length threshold in UTF-16 code units.
  ///   Must be positive and at most [`MAX_TOKEN_LENGTH_LIMIT`](crate::core::analysis::standard::standard_tokenizer::MAX_TOKEN_LENGTH_LIMIT)
  ///   (`1024 * 1024`).
  ///
  /// # Errors
  ///
  /// Returns [`LuceneErrorKind::IllegalArgument`](crate::core::util::error::lucene_error::LuceneErrorKind::IllegalArgument) if `max_token_len` is invalid.
  pub fn with_max_token_len(max_token_len: usize) -> Result<CharTokenizer<WhitespaceTokenizer>> {
    CharTokenizer::with_max_token_len(default_attribute()?, max_token_len, WhitespaceTokenizer)
  }
  /// Constructs a [`WhitespaceTokenizer`] with custom attributes and a maximum token length.
  ///
  /// # Arguments
  ///
  /// * `att` — the [`Attributes`] to use for this tokenizer.
  /// * `max_token_len` — token length threshold in UTF-16 code units.
  ///   Must be positive and at most [`MAX_TOKEN_LENGTH_LIMIT`](crate::core::analysis::standard::standard_tokenizer::MAX_TOKEN_LENGTH_LIMIT)
  ///   (`1024 * 1024`).
  ///
  /// # Errors
  ///
  /// Returns [`LuceneErrorKind::IllegalArgument`](crate::core::util::error::lucene_error::LuceneErrorKind::IllegalArgument) if `max_token_len` is invalid.
  pub fn with_max_token_len_and_att(
    att: Attributes,
    max_token_len: usize,
  ) -> Result<CharTokenizer<WhitespaceTokenizer>> {
    CharTokenizer::with_max_token_len(att, max_token_len, WhitespaceTokenizer)
  }
}
impl CharTokenizerBase for WhitespaceTokenizer {
  /// Collects characters outside the tokenizer's whitespace set.
  fn is_token_char(&self, c: &char) -> bool {
    !matches!(
      *c,
      '\u{0009}'..='\u{000d}'
        | '\u{001c}'..='\u{0020}'
        | '\u{1680}'
        | '\u{2000}'..='\u{2006}'
        | '\u{2008}'..='\u{200a}'
        | '\u{2028}'..='\u{2029}'
        | '\u{205f}'
        | '\u{3000}'
    )
  }
}
