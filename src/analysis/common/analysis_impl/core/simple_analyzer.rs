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
use super::letter_tokenizer::LetterTokenizer;
use super::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::NormalizeTokenStream;
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::analysis::util::char_tokenizer::CharTokenizer;
use crate::core::util::error::lucene_error::Result;

/// Splits text with a [`LetterTokenizer`] and lowercases each token with [`LowerCaseFilter`].
/// Normalization applies only the lowercase filter.
pub struct SimpleAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl SimpleAnalyzer {
  /// Creates an analyzer with a letter tokenizer and a lowercase filter.
  pub fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Default for SimpleAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}

impl Analyzer for SimpleAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = LetterTokenizer::new()?;
    Ok(TokenStreamComponents::new(
      LowerCaseFilter::new(tokenizer),
      None,
    ))
  }

  fn normalize_from_ts(
    &self,
    _field_name: &str,
    input: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    Ok(LowerCaseFilter::new(Box::new(input)).into())
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(SimpleAnalyzer);

/// Concrete token stream used by the simple analyzer.
pub type SimpleAnalyzerTS = LowerCaseFilter<CharTokenizer<LetterTokenizer>>;

#[cfg(not(test))]
impl BuiltinTokenStream for SimpleAnalyzerTS {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    let tokenizer = self.token_filter_base.input.concrete_stream()?;
    Some(LowerCaseFilter::new(tokenizer))
  }
}
