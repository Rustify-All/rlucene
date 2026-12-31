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
use super::uax29_url_email_tokenizer::UAX29URLEmailTokenizer;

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

/// Tokenizes words, URLs and email addresses, then lowercases and removes stop words.
pub struct UAX29URLEmailAnalyzer {
  max_token_length: Arc<AtomicUsize>,
  stopwords: Arc<CharArraySet>,
  stored_value: AnalyzerStoredValue,
}
impl UAX29URLEmailAnalyzer {
  pub const DEFAULT_MAX_TOKEN_LENGTH: usize =
    crate::core::analysis::standard::standard_analyzer::DEFAULT_MAX_TOKEN_LENGTH;
  pub fn with_stop_words<S: Into<Arc<CharArraySet>>>(stopwords: S) -> Self {
    Self {
      max_token_length: Arc::new(AtomicUsize::new(Self::DEFAULT_MAX_TOKEN_LENGTH)),
      stopwords: stopwords.into(),
      stored_value: AnalyzerStoredValue::new(),
    }
  }
  pub fn new() -> Self {
    Self::with_stop_words(STOP_WORDS_SET.clone())
  }
  pub fn from_reader<R: Reader>(stopwords: R) -> Result<Self> {
    Ok(Self::with_stop_words(Self::load_stopword_set_from_reader(
      stopwords,
    )?))
  }
  /// The tokenizer checks the limit when components are created or reused.
  pub fn set_max_token_length(&mut self, length: usize) {
    self.max_token_length.store(length, Ordering::Relaxed);
  }
  pub fn get_max_token_length(&self) -> usize {
    self.max_token_length.load(Ordering::Relaxed)
  }
}
impl Default for UAX29URLEmailAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}

/// The complete filter chain used for analysis and indexing.
pub type UAX29URLEmailAnalyzerTS =
  FilteringTokenFilter<LowerCaseFilter<UAX29URLEmailTokenizer>, StopFilter>;

#[cfg(not(test))]
impl BuiltinTokenStream for UAX29URLEmailAnalyzerTS {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    let (input, stop_filter) = self.borrow_input();
    let source = input.token_filter_base.input.concrete_stream()?;
    Some(FilteringTokenFilter::new(
      LowerCaseFilter::new(source),
      stop_filter,
    ))
  }
}

impl Analyzer for UAX29URLEmailAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let mut src = UAX29URLEmailTokenizer::new()?;
    src.set_max_token_length(self.get_max_token_length())?;

    let tok = LowerCaseFilter::new(src);
    let tok = StopFilter::new(tok, Arc::clone(&self.stopwords));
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
impl StopWordAnalyzerBase for UAX29URLEmailAnalyzer {
  fn get_stop_words(&self) -> &CharArraySet {
    &self.stopwords
  }
}
crate::impl_analyzer_close!(UAX29URLEmailAnalyzer);
