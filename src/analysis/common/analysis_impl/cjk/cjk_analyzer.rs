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
use super::cjk_bigram_filter::CJKBigramFilter;
use super::cjk_width_filter::CJKWidthFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::standard::standard_tokenizer::StandardTokenizer;
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::stop_word_analyzer_base::StopWordAnalyzerBase;
use crate::core::analysis::token_stream::NormalizeTokenStream;
use crate::core::util::error::lucene_error::Result;
use std::sync::{Arc, LazyLock};

pub const DEFAULT_STOPWORD_FILE: &str = "stopwords.txt";
static DEFAULT_STOP_SET: LazyLock<Arc<CharArraySet>> = LazyLock::new(|| {
  let mut words = CharArraySet::new(false);
  words.add_all(
    include_str!("stopwords.txt")
      .lines()
      .filter(|s| !s.starts_with('#'))
      .map(|word| word.trim_matches(|ch| ch <= ' '))
      .filter(|word| !word.is_empty()),
  );
  Arc::new(words)
});

/// Normalizes width and case, forms CJK bigrams and removes stopwords.
pub struct CJKAnalyzer {
  stopwords: Arc<CharArraySet>,
  stored_value: AnalyzerStoredValue,
}

impl CJKAnalyzer {
  pub fn get_default_stop_set() -> &'static CharArraySet {
    &DEFAULT_STOP_SET
  }

  pub fn new() -> Self {
    Self::with_stop_words(DEFAULT_STOP_SET.clone())
  }

  pub fn with_stop_words<S: Into<Arc<CharArraySet>>>(stopwords: S) -> Self {
    Self {
      stopwords: stopwords.into(),
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Default for CJKAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}
pub type CJKAnalyzerTS =
  StopFilter<CJKBigramFilter<LowerCaseFilter<CJKWidthFilter<StandardTokenizer>>>>;
impl Analyzer for CJKAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let source = StandardTokenizer::new()?;
    // Fold widths first because kana and voice marks can combine.
    let result = CJKWidthFilter::new(source);
    let result = LowerCaseFilter::new(result);
    let result = CJKBigramFilter::new(result);
    Ok(TokenStreamComponents::new(
      StopFilter::new(result, self.stopwords.clone()),
      None,
    ))
  }

  fn normalize_from_ts(
    &self,
    _field_name: &str,
    input: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    let result = CJKWidthFilter::new(Box::new(input));
    Ok(LowerCaseFilter::new(result).into())
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

impl StopWordAnalyzerBase for CJKAnalyzer {
  fn get_stop_words(&self) -> &CharArraySet {
    &self.stopwords
  }
}
crate::impl_analyzer_close!(CJKAnalyzer);
