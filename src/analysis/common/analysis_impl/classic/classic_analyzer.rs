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
use super::classic_filter::ClassicFilter;
use super::classic_tokenizer::ClassicTokenizer;
/// Common English stop words used by [`ClassicAnalyzer::new`].
pub use crate::analysis::common::analysis_impl::en::english_analyzer::ENGLISH_STOP_WORDS_SET as STOP_WORDS_SET;
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::analysis::{
  analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents},
  char_array_set::CharArraySet,
  filtering_token_filter::FilteringTokenFilter,
  lower_case_filter::LowerCaseFilter,
  reader::Reader,
  stop_filter::StopFilter,
  stop_word_analyzer_base::StopWordAnalyzerBase,
  token_stream::NormalizeTokenStream,
};
use crate::core::util::error::lucene_error::Result;
use std::sync::{
  Arc,
  atomic::{AtomicUsize, Ordering},
};

/// Analyzes text with the rules used by Lucene's `StandardAnalyzer` before version 3.1.
///
/// [`ClassicTokenizer`] identifies the token types that [`ClassicFilter`] uses to strip
/// possessive suffixes and dots in acronyms. [`LowerCaseFilter`] then lowercases each term before
/// [`StopFilter`] removes stop words. For example, `O'Reilly's` and `U.S.A.` become `o'reilly`
/// and `usa`.
///
/// Single-term normalization only lowercases the input.
pub struct ClassicAnalyzer {
  max_token_length: Arc<AtomicUsize>,
  stopwords: Arc<CharArraySet>,
  stored_value: AnalyzerStoredValue,
}
impl ClassicAnalyzer {
  /// Default maximum token length of 255 UTF-16 code units.
  pub const DEFAULT_MAX_TOKEN_LENGTH: usize = 255;
  /// Uses the supplied stop words. The filter looks up each term after lowercasing it.
  pub fn with_stop_words<S: Into<Arc<CharArraySet>>>(stopwords: S) -> Self {
    Self {
      max_token_length: Arc::new(AtomicUsize::new(Self::DEFAULT_MAX_TOKEN_LENGTH)),
      stopwords: stopwords.into(),
      stored_value: AnalyzerStoredValue::new(),
    }
  }
  /// Creates an analyzer with the default English [`STOP_WORDS_SET`].
  pub fn new() -> Self {
    Self::with_stop_words(STOP_WORDS_SET.clone())
  }
  /// Reads one stop word per line and closes the reader. Blank lines are ignored and each
  /// remaining line is trimmed without changing its case.
  pub fn from_reader<R: Reader>(stopwords: R) -> Result<Self> {
    Ok(Self::with_stop_words(Self::load_stopword_set_from_reader(
      stopwords,
    )?))
  }
  /// Sets the maximum token length in UTF-16 code units. Longer matches are skipped, leaving a
  /// gap in the token positions.
  ///
  /// The next call to [`Analyzer::token_stream`] or [`Analyzer::token_stream_from_text`] applies
  /// the limit, even when reusing a stream. A limit of zero fails at that point.
  pub fn set_max_token_length(&mut self, length: usize) {
    self.max_token_length.store(length, Ordering::Relaxed);
  }
  /// Returns the configured limit in UTF-16 code units.
  pub fn get_max_token_length(&self) -> usize {
    self.max_token_length.load(Ordering::Relaxed)
  }
}
impl Default for ClassicAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}

/// The indexing stream, from [`ClassicTokenizer`] through [`ClassicFilter`], [`LowerCaseFilter`]
/// and [`StopFilter`].
pub type ClassicAnalyzerTS =
  FilteringTokenFilter<LowerCaseFilter<ClassicFilter<ClassicTokenizer>>, StopFilter>;

#[cfg(not(test))]
impl BuiltinTokenStream for ClassicAnalyzerTS {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    let (input, stop_filter) = self.borrow_input();
    // Keep ClassicFilter in the packed stream so its type-based edits still precede lowercasing.
    let source = input.token_filter_base.input.concrete_stream()?;
    Some(FilteringTokenFilter::new(
      LowerCaseFilter::new(source),
      stop_filter,
    ))
  }
}

impl Analyzer for ClassicAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let mut src = ClassicTokenizer::new()?;
    src.set_max_token_length(self.get_max_token_length())?;
    let src = ClassicFilter::new(src);
    let tok = LowerCaseFilter::new(src);
    let tok = StopFilter::new(tok, Arc::clone(&self.stopwords));
    // Share the setting so a cached tokenizer picks up changes when it receives its next reader.
    Ok(TokenStreamComponents::with_max_token_length(
      tok.into(),
      Some(Arc::clone(&self.max_token_length)),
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
impl StopWordAnalyzerBase for ClassicAnalyzer {
  fn get_stop_words(&self) -> &CharArraySet {
    &self.stopwords
  }
}
crate::impl_analyzer_close!(ClassicAnalyzer);
