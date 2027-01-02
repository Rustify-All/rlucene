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
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use std::collections::HashMap;
use std::sync::Arc;

/// Common options for filters that load word sets. `ignoreCase` defaults to false. If `words`
/// names files, `format` selects the parser. Without `words`, leave `format` unset so the caller
/// can supply the default set during [`Self::inform`].
///
/// The default `wordset` format reads one entry per line, preserving internal whitespace and
/// skipping blank lines and lines that start with `#`. The `snowball` format splits a line into
/// words and ignores text after `|`.
pub struct AbstractWordsFileFilterFactory<W = ()> {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  pub(in crate::analysis::common::analysis_impl) words: W,
  word_files: Option<String>,
  format: Option<String>,
  ignore_case: bool,
}

impl AbstractWordsFileFilterFactory {
  /// One word per line, with optional comment lines.
  pub const FORMAT_WORDSET: &'static str = "wordset";
  /// Whitespace-separated words with vertical-bar comments.
  pub const FORMAT_SNOWBALL: &'static str = "snowball";

  /// Consumes word file, format and case options.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let word_files = args.remove("words");
    let format = args
      .remove("format")
      .or_else(|| word_files.as_ref().map(|_| Self::FORMAT_WORDSET.to_owned()));
    let ignore_case = AbstractAnalysisFactory::get_boolean(args, "ignoreCase", false);
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      words: (),
      word_files,
      format,
      ignore_case,
    })
  }

  /// Consumes the parsed configuration, loads the named files or invokes the supplied default
  /// word provider, and returns a factory with a shared word set. Unknown formats and a format
  /// without files are errors.
  pub fn inform<L: ResourceLoader + ?Sized, F: FnOnce(bool) -> CharArraySet>(
    self,
    loader: &L,
    create_default_words: F,
  ) -> Result<AbstractWordsFileFilterFactory<Arc<CharArraySet>>> {
    let words = self
      .load_words(loader, |ignore_case| {
        Some(create_default_words(ignore_case))
      })?
      .ok_or_else(|| LuceneError::illegal_argument("No word files specified"))?;
    Ok(self.with_words(Arc::new(words)))
  }

  // A list with no file names yields `None`. An empty file yields an empty set. Keep-word filters
  // use this distinction to choose between passing the stream through and rejecting every token.
  pub(crate) fn load_words<L: ResourceLoader + ?Sized, F: FnOnce(bool) -> Option<CharArraySet>>(
    &self,
    loader: &L,
    create_default_words: F,
  ) -> Result<Option<CharArraySet>> {
    if let Some(files) = &self.word_files {
      let format = self.format.as_deref().unwrap_or(Self::FORMAT_WORDSET);
      if format.eq_ignore_ascii_case(Self::FORMAT_WORDSET) {
        AbstractAnalysisFactory::get_word_set(loader, files, self.ignore_case)
      } else if format.eq_ignore_ascii_case(Self::FORMAT_SNOWBALL) {
        AbstractAnalysisFactory::get_snowball_word_set(loader, files, self.ignore_case)
      } else {
        Err(LuceneError::illegal_argument(format!(
          "Unknown 'format' specified for 'words' file: {format}"
        )))
      }
    } else {
      if let Some(format) = &self.format {
        return Err(LuceneError::illegal_argument(format!(
          "'format' can not be specified w/o an explicit 'words' file: {format}"
        )));
      }
      Ok(create_default_words(self.ignore_case))
    }
  }
}

impl<W> AbstractWordsFileFilterFactory<W> {
  // Preserve the parsed options when replacing the unloaded marker with a shared set or the
  // pass-through marker.
  pub(crate) fn with_words<U>(self, words: U) -> AbstractWordsFileFilterFactory<U> {
    AbstractWordsFileFilterFactory {
      words,
      base: self.base,
      word_files: self.word_files,
      format: self.format,
      ignore_case: self.ignore_case,
    }
  }
}

impl AbstractWordsFileFilterFactory<Arc<CharArraySet>> {
  /// Returns the initialized word set.
  pub fn get_words(&self) -> &Arc<CharArraySet> {
    &self.words
  }
}

impl<W> AbstractWordsFileFilterFactory<W> {
  /// The comma-separated resource names.
  pub fn get_word_files(&self) -> Option<&str> {
    self.word_files.as_deref()
  }
  /// The configured or default file format.
  pub fn get_format(&self) -> Option<&str> {
    self.format.as_deref()
  }
  /// Whether words are compared ignoring case.
  pub fn is_ignore_case(&self) -> bool {
    self.ignore_case
  }
}
