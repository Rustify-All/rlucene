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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::wordlist_loader::WordlistLoader;
use crate::core::util::error::lucene_error::Result;
use std::path::Path;

/// Base trait for analyzers that use stop word sets, introduced in Lucene 3.1.
///
/// Store distinct stop words in a `CharArraySet`. When loading a list from
/// a UTF-8 file or another reader, prepare the set before constructing the
/// analyzer, release the reader and propagate any I/O errors.
pub trait StopWordAnalyzerBase: Analyzer {
  /// Returns the analyzer's immutable stop word set, or an empty set if it has none.
  fn get_stop_words(&self) -> &CharArraySet;

  /// Returns the stop words used by this analyzer.
  fn get_stopword_set(&self) -> &CharArraySet {
    self.get_stop_words()
  }

  /// Loads a UTF-8 word list from a file.
  fn load_stopword_set(path: &Path) -> Result<CharArraySet>
  where
    Self: Sized,
  {
    let mut reader = ReaderEnum::from(std::fs::read_to_string(path)?);
    WordlistLoader::get_word_set(&mut reader)
  }

  /// Loads one word per line and closes the supplied reader.
  fn load_stopword_set_from_reader<R: Reader>(mut reader: R) -> Result<CharArraySet>
  where
    Self: Sized,
  {
    let result = WordlistLoader::get_word_set(&mut reader);
    reader.close()?;
    result
  }
}
/// Clones the supplied set, preserving its case sensitivity, or creates
/// an empty set when no stop words were supplied.
pub(crate) fn init_stop_wors(stop_words: Option<&CharArraySet>) -> CharArraySet {
  match stop_words {
    // Keep the analyzer's stop words independent of the caller's set.
    Some(v) => v.clone(),
    None => CharArraySet::empty_set(),
  }
}
