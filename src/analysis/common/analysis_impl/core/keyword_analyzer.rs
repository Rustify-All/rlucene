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
use super::keyword_tokenizer::KeywordTokenizer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::util::error::lucene_error::Result;

/// Treats the entire input as one token, including empty strings.
/// Useful for zip codes, identifiers and product names.
#[derive(Default)]
pub struct KeywordAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl KeywordAnalyzer {
  /// Creates a keyword analyzer with global component reuse.
  pub fn new() -> Self {
    Self::default()
  }
}

impl Analyzer for KeywordAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    Ok(TokenStreamComponents::new(KeywordTokenizer::new()?, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(KeywordAnalyzer);
