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
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::character::Character;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

pub const DEFAULT_MAX_WORD_COUNT: i32 = i32::MAX;
pub const DEFAULT_MAX_TOKEN_LENGTH: i32 = i32::MAX;

/// Controls the position, exceptions and size limits used by [`CapitalizationFilter`].
#[derive(Clone)]
pub struct CapitalizationOptions {
  pub only_first_word: bool,
  pub keep: Option<Arc<CharArraySet>>,
  pub force_first_letter: bool,
  pub ok_prefix: Arc<[Vec<char>]>,
  pub min_word_length: i32,
  pub max_word_count: i32,
  pub max_token_length: i32,
}
impl Default for CapitalizationOptions {
  fn default() -> Self {
    Self {
      only_first_word: true,
      keep: None,
      force_first_letter: true,
      ok_prefix: Arc::default(),
      min_word_length: 0,
      max_word_count: DEFAULT_MAX_WORD_COUNT,
      max_token_length: DEFAULT_MAX_TOKEN_LENGTH,
    }
  }
}
impl CapitalizationOptions {
  pub(super) fn validate(&self) -> Result<()> {
    if self.min_word_length < 0 {
      return Err(LuceneError::illegal_argument(
        "minWordLength must be greater than or equal to zero",
      ));
    }
    if self.max_word_count < 1 {
      return Err(LuceneError::illegal_argument(
        "maxWordCount must be greater than zero",
      ));
    }
    if self.max_token_length < 1 {
      return Err(LuceneError::illegal_argument(
        "maxTokenLength must be greater than zero",
      ));
    }
    Ok(())
  }
}
/// Capitalizes words within a token, optionally retaining configured spellings.
pub struct CapitalizationFilter<T> {
  base: TokenFilterBase<T>,
  options: CapitalizationOptions,
  backup: Vec<char>,
}
impl<T: TokenStream> CapitalizationFilter<T> {
  pub fn new(input: T) -> Self {
    Self::with_validated_options(input, CapitalizationOptions::default())
  }
  pub fn with_options(input: T, options: CapitalizationOptions) -> Result<Self> {
    options.validate()?;
    Ok(Self::with_validated_options(input, options))
  }
  pub(super) fn with_validated_options(mut input: T, options: CapitalizationOptions) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
      options,
      backup: Vec::new(),
    }
  }
  fn process_word(options: &CapitalizationOptions, word: &mut [char], word_count: usize) {
    if word.is_empty() {
      return;
    }
    // Java applies Character case conversion to individual chars, leaving surrogate pairs intact.
    let lower = |c: &mut char| {
      if c.len_utf16() == 1 {
        *c = Character::to_lower_case(*c)
      }
    };
    if options.only_first_word && word_count > 0 {
      word.iter_mut().for_each(lower);
      return;
    }
    if options
      .keep
      .as_ref()
      .is_some_and(|keep| keep.contains_key(word, 0, word.len()))
    {
      if word_count == 0 && options.force_first_letter && word[0].len_utf16() == 1 {
        word[0] = Character::to_upper_case(word[0]);
      }
      return;
    }
    if word.len() < options.min_word_length as usize
      && word.iter().map(|c| c.len_utf16()).sum::<usize>() < options.min_word_length as usize
    {
      return;
    }
    if options
      .ok_prefix
      .iter()
      .any(|prefix| word.starts_with(prefix))
    {
      return;
    }
    if word[0].len_utf16() == 1 {
      word[0] = Character::to_upper_case(word[0]);
    }
    word[1..].iter_mut().for_each(lower);
  }
}
impl<T: TokenStream> TokenStream for CapitalizationFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (length, buffer) = att.char_term_buffer_mut()?;
    let term = &mut buffer[..length];
    let options = &self.options;
    if options.max_word_count < DEFAULT_MAX_WORD_COUNT {
      // Make a backup in case we exceed the word count.
      self.backup.clear();
      self.backup.extend_from_slice(term);
    }
    let limit = options.max_token_length as usize;
    if length.saturating_mul(2) < limit || term.iter().map(|c| c.len_utf16()).sum::<usize>() < limit
    {
      let mut word_count = 0;
      let mut last_word_start = 0;
      let mut i = 0;
      while i < length {
        if (term[i] <= ' ' || term[i] == '.') && i > last_word_start {
          Self::process_word(options, &mut term[last_word_start..i], word_count);
          word_count += 1;
          last_word_start = i + 1;
          i += 1;
        }
        i += 1;
      }
      // Process the last word.
      if last_word_start < length {
        Self::process_word(options, &mut term[last_word_start..], word_count);
        word_count += 1;
      }
      if word_count > options.max_word_count as usize {
        term.copy_from_slice(&self.backup);
      }
    }
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for CapitalizationFilter<T> {}
impl<T: TokenStream> Closeable for CapitalizationFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
