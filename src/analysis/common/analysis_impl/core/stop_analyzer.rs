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
use super::simple_analyzer::SimpleAnalyzerTS;
use super::stop_filter::StopFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::filtering_token_filter::FilteringTokenFilter;
use crate::core::analysis::reader::Reader;
use crate::core::analysis::stop_word_analyzer_base::StopWordAnalyzerBase;
use crate::core::analysis::token_stream::NormalizeTokenStream;
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::util::error::lucene_error::Result;
use std::path::Path;
use std::sync::Arc;

/// Splits on non-letters, lowercases each token and removes stop words.
pub struct StopAnalyzer {
  stopwords: Arc<CharArraySet>,
  stored_value: AnalyzerStoredValue,
}

impl StopAnalyzer {
  /// Takes ownership of the supplied stop set or shares an immutable set.
  pub fn new<S: Into<Arc<CharArraySet>>>(stop_words: S) -> Self {
    Self {
      stopwords: stop_words.into(),
      stored_value: AnalyzerStoredValue::new(),
    }
  }

  /// Loads stop words from a UTF-8 file.
  pub fn from_path<P: AsRef<Path>>(path: P) -> Result<Self> {
    Ok(Self::new(Self::load_stopword_set(path.as_ref())?))
  }

  /// Loads stop words from a reader and closes it.
  pub fn from_reader<R: Reader>(stopwords: R) -> Result<Self> {
    Ok(Self::new(Self::load_stopword_set_from_reader(stopwords)?))
  }
}

impl StopWordAnalyzerBase for StopAnalyzer {
  fn get_stop_words(&self) -> &CharArraySet {
    &self.stopwords
  }
}

impl Analyzer for StopAnalyzer {
  /// Creates a letter tokenizer followed by lowercasing and stop-word removal. Each stream shares
  /// the analyzer’s stop set.
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let source = LetterTokenizer::new()?;
    Ok(TokenStreamComponents::new(
      StopFilter::new(LowerCaseFilter::new(source), Arc::clone(&self.stopwords)),
      None,
    ))
  }

  /// Lowercases a single term without splitting it or removing stop words.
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

crate::impl_analyzer_close!(StopAnalyzer);

/// Concrete stream for a stop analyzer.
pub type StopAnalyzerTS = FilteringTokenFilter<SimpleAnalyzerTS, StopFilter>;

#[cfg(not(test))]
impl BuiltinTokenStream for StopAnalyzerTS {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    let (input, stop_filter) = self.borrow_input();
    Some(FilteringTokenFilter::new(
      input.concrete_stream()?,
      stop_filter,
    ))
  }
}
