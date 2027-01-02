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
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::standard::standard_tokenizer::{
  MAX_TOKEN_LENGTH_LIMIT, StandardTokenizer,
};
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::stop_word_analyzer_base::{StopWordAnalyzerBase, init_stop_wors};
use crate::core::analysis::token_stream::NormalizeTokenStream;
#[cfg(not(test))]
use crate::core::analysis::token_stream::{BuiltinTokenStream, ConcreteTokenStream};
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

static EMPTY_STOP_WORDS: LazyLock<CharArraySet> = LazyLock::new(|| init_stop_wors(None));

/// Default maximum token length in UTF-16 code units.
pub const DEFAULT_MAX_TOKEN_LENGTH: usize = 255;
/// Processes the output of [`StandardTokenizer`] with `LowerCaseFilter`
/// and `StopFilter`. The stop word set is empty, so all lowercased terms
/// pass through the stop filter. Normalization applies only the
/// lowercase filter.
///
/// Introduced in Lucene 3.1.
pub struct StandardAnalyzer {
  max_token_length: Arc<AtomicUsize>,
  stored_value: AnalyzerStoredValue,
}

impl Default for StandardAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}

impl StandardAnalyzer {
  /// Builds an analyzer with no stop words.
  pub fn new() -> Self {
    Self {
      max_token_length: Arc::new(AtomicUsize::new(DEFAULT_MAX_TOKEN_LENGTH)),
      stored_value: AnalyzerStoredValue::new(),
    }
  }
  /// Sets the token length limit in UTF-16 code units for the next reader,
  /// including reused streams. The default is [`DEFAULT_MAX_TOKEN_LENGTH`].
  ///
  /// The scanner splits long runs at its window boundary, keeping complete
  /// Unicode characters together. To discard long tokens, increase the
  /// limit and filter the resulting tokens by length.
  ///
  /// Returns an error for zero or a value above [`MAX_TOKEN_LENGTH_LIMIT`].
  pub fn set_max_token_length(&mut self, length: usize) -> Result<()> {
    if length < 1 {
      return Err(LuceneError::illegal_argument(
        "maxTokenLength must be greater than zero",
      ));
    } else if length > MAX_TOKEN_LENGTH_LIMIT {
      return Err(LuceneError::illegal_argument(format!(
        "maxTokenLength may not exceed {MAX_TOKEN_LENGTH_LIMIT}"
      )));
    }
    self.max_token_length.store(length, Ordering::Relaxed);
    Ok(())
  }

  /// Returns the current maximum token length. See [`Self::set_max_token_length`].
  pub fn get_max_token_length(&self) -> usize {
    self.max_token_length.load(Ordering::Relaxed)
  }
}

/// Standard tokenization followed by lowercasing and a pass-through [`StopFilter`]. The default
/// analyzer has no stop words.
pub type StandardAnalyzerTS = StopFilter<LowerCaseFilter<StandardTokenizer>>;

#[cfg(not(test))]
impl BuiltinTokenStream for StandardAnalyzerTS {
  fn concrete_stream(&mut self) -> Option<impl ConcreteTokenStream + '_> {
    let (input, stop_words) = self.borrow_input();
    let tokenizer = input.token_filter_base.input.packed_stream()?;
    Some(StopFilter::with_stop_words(
      LowerCaseFilter::new(tokenizer),
      stop_words,
    ))
  }
}

impl Analyzer for StandardAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let mut src = StandardTokenizer::new()?;
    src.set_max_token_length(self.get_max_token_length())?;
    let tok = StopFilter::with_empty_stop_words(LowerCaseFilter::new(src));
    // Share the setting with the cached chain. TokenStreamComponents applies it again before
    // setting each new reader.
    Ok(TokenStreamComponents::with_max_token_length(
      tok.into(),
      Some(Arc::clone(&self.max_token_length)),
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }

  fn normalize_from_ts(
    &self,
    _field_name: &str,
    in_: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    Ok(LowerCaseFilter::new(Box::new(in_)).into())
  }
}

crate::impl_analyzer_close!(StandardAnalyzer);

impl StopWordAnalyzerBase for StandardAnalyzer {
  fn get_stop_words(&self) -> &CharArraySet {
    &EMPTY_STOP_WORDS
  }
}
