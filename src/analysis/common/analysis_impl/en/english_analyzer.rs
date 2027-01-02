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
use super::super::miscellaneous::set_keyword_marker_filter::SetKeywordMarkerFilter;
use super::english_possessive_filter::EnglishPossessiveFilter;
use super::porter_stem_filter::PorterStemFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::standard::standard_tokenizer::StandardTokenizer;
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::stop_word_analyzer_base::StopWordAnalyzerBase;
use crate::core::analysis::token_stream::NormalizeTokenStream;
use crate::core::util::error::lucene_error::Result;
use std::sync::{Arc, LazyLock};

/// Common English words omitted by the default stop filter. The lazily initialized,
/// case-sensitive set is shared for lookup. The stop filter factory copies it into a set with the
/// requested case policy.
pub static ENGLISH_STOP_WORDS_SET: LazyLock<CharArraySet> = LazyLock::new(|| {
  let mut words = CharArraySet::new(false);
  words.add_all([
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "if", "in", "into", "is", "it",
    "no", "not", "of", "on", "or", "such", "that", "the", "their", "then", "there", "these",
    "they", "this", "to", "was", "will", "with",
  ]);
  words
});

/// English analysis with possessive removal, lowercasing, stop words and
/// Porter stemming. Exclusions apply after lowercasing.
pub struct EnglishAnalyzer {
  stopwords: Arc<CharArraySet>,
  stem_exclusion_set: Option<Arc<CharArraySet>>,
  stored_value: AnalyzerStoredValue,
}
impl EnglishAnalyzer {
  pub fn get_default_stop_set() -> &'static CharArraySet {
    &ENGLISH_STOP_WORDS_SET
  }
  pub fn new() -> Self {
    static DEFAULT_STOP_SET: LazyLock<Arc<CharArraySet>> =
      LazyLock::new(|| Arc::new(ENGLISH_STOP_WORDS_SET.clone()));
    Self::with_stop_words(Arc::clone(&DEFAULT_STOP_SET))
  }
  pub fn with_stop_words<S: Into<Arc<CharArraySet>>>(stopwords: S) -> Self {
    Self {
      stopwords: stopwords.into(),
      stem_exclusion_set: None,
      stored_value: AnalyzerStoredValue::new(),
    }
  }
  pub fn with_stem_exclusion_set<S: Into<Arc<CharArraySet>>, E: Into<Arc<CharArraySet>>>(
    stopwords: S,
    stem_exclusion_set: E,
  ) -> Self {
    let mut analyzer = Self::with_stop_words(stopwords);
    let stem_exclusion_set = stem_exclusion_set.into();
    if stem_exclusion_set.size() != 0 {
      analyzer.stem_exclusion_set = Some(stem_exclusion_set);
    }
    analyzer
  }
}
impl Default for EnglishAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}
type EnglishStopStream = StopFilter<LowerCaseFilter<EnglishPossessiveFilter<StandardTokenizer>>>;
pub type EnglishAnalyzerTS = PorterStemFilter<EnglishStopStream>;
pub type EnglishAnalyzerWithExclusionsTS =
  PorterStemFilter<SetKeywordMarkerFilter<EnglishStopStream>>;

impl Analyzer for EnglishAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let source = StandardTokenizer::new()?;
    let result = EnglishPossessiveFilter::new(source);
    let result = LowerCaseFilter::new(result);
    let result = StopFilter::new(result, Arc::clone(&self.stopwords));
    if let Some(exclusions) = &self.stem_exclusion_set {
      let result = SetKeywordMarkerFilter::new(result, Arc::clone(exclusions));
      return Ok(TokenStreamComponents::new(
        PorterStemFilter::new(result),
        None,
      ));
    }
    Ok(TokenStreamComponents::new(
      PorterStemFilter::new(result),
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
impl StopWordAnalyzerBase for EnglishAnalyzer {
  fn get_stop_words(&self) -> &CharArraySet {
    &self.stopwords
  }
}
crate::impl_analyzer_close!(EnglishAnalyzer);
