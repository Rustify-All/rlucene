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
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Replaces matches within each term. The replacement can refer to captured groups with `$1`,
/// `$2` and so on. Escape a literal `$` or `\` with a backslash. Removing the entire term leaves
/// an empty token in the stream.
pub struct PatternReplaceFilter<T> {
  base: TokenFilterBase<T>,
  replacement: Arc<str>,
  all: bool,
  pattern: Pattern,
  text: String,
  transformed: String,
}

impl<T: TokenStream> PatternReplaceFilter<T> {
  /// Use `None` to delete matched text. Set `all` to replace every match instead of just the
  /// first.
  pub fn new(input: T, pattern: Pattern, replacement: Option<&str>, all: bool) -> Self {
    Self::with_replacement(
      input,
      pattern,
      Arc::from(replacement.unwrap_or_default()),
      all,
    )
  }

  pub(super) fn with_replacement(
    mut input: T,
    pattern: Pattern,
    replacement: Arc<str>,
    all: bool,
  ) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
      replacement,
      all,
      pattern,
      text: String::new(),
      transformed: String::new(),
    }
  }
}

impl<T: TokenStream> TokenStream for PatternReplaceFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.input.get_attribute_source_mut();
    let (len, buffer) = att.char_term_buffer()?;
    self.text.clear();
    self.text.extend(&buffer[..len]);
    if self.pattern.replace(
      &self.text,
      &self.replacement,
      self.all,
      &mut self.transformed,
    )? {
      att.set_empty()?.append_str(Some(&self.transformed))?;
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
    self.base.input.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.input.get_attribute_source_mut()
  }
}

impl<T: TokenStream> TokenFilter for PatternReplaceFilter<T> {}
impl<T: TokenStream> Closeable for PatternReplaceFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
