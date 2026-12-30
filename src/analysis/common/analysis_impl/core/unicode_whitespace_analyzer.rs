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
use super::unicode_whitespace_tokenizer::UnicodeWhitespaceTokenizer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::util::char_tokenizer::CharTokenizer;
use crate::core::util::error::lucene_error::Result;

/// An analyzer that uses [`UnicodeWhitespaceTokenizer`].
pub struct UnicodeWhitespaceAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl UnicodeWhitespaceAnalyzer {
  /// Creates an analyzer that splits on Unicode whitespace.
  pub fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Default for UnicodeWhitespaceAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}

impl Analyzer for UnicodeWhitespaceAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    Ok(TokenStreamComponents::new(
      UnicodeWhitespaceTokenizer::new()?,
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(UnicodeWhitespaceAnalyzer);

/// Concrete token stream used by the Unicode whitespace analyzer.
pub type UnicodeWhitespaceAnalyzerTS = CharTokenizer<UnicodeWhitespaceTokenizer>;
