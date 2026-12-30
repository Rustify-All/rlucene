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
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::util::char_tokenizer::{CharTokenizer, DEFAULT_MAX_WORD_LEN};
use crate::core::util::error::lucene_error::Result;

/// An [`Analyzer`] that uses [`WhitespaceTokenizer`].
///
/// Introduced in Lucene 3.1.
pub struct WhitespaceAnalyzer {
  max_token_length: usize,
  stored_value: AnalyzerStoredValue,
}
impl Default for WhitespaceAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}

impl WhitespaceAnalyzer {
  /// Creates an analyzer with a token length threshold of 255 UTF-16 code units.
  pub fn new() -> Self {
    Self::with_max_token_length(DEFAULT_MAX_WORD_LEN)
  }
  /// Sets the token length threshold in UTF-16 code units. The tokenizer
  /// checks the length after each whole character, so a supplementary
  /// character can take a token one unit past the threshold.
  ///
  /// The analyzer stores `max_token_length` here. Creating the tokenizer
  /// returns an error if the value is zero or exceeds 1,048,576.
  pub fn with_max_token_length(max_token_length: usize) -> Self {
    Self {
      max_token_length,
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}
impl Analyzer for WhitespaceAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    Ok(TokenStreamComponents::new(
      WhitespaceTokenizer::with_max_token_len(self.max_token_length)?,
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(WhitespaceAnalyzer);

pub type WhitespaceAnalyzerTS = CharTokenizer<WhitespaceTokenizer>;
