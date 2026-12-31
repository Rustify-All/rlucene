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

/// The first matching rule sets the token type and flags. Its template can use captured text to
/// construct the type. Later filters can use the type for synonyms or the flags to discard the
/// original. This filter leaves the term itself unchanged.
pub struct PatternTypingFilter<T> {
  base: TokenFilterBase<T>,
  rules: Arc<[PatternTypingRule]>,
  text: String,
  type_name: String,
}

impl<T: TokenStream> PatternTypingFilter<T> {
  pub fn new<I: Into<Arc<[PatternTypingRule]>>>(mut input: T, rules: I) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::Type]);
    att.ensure_flags_attribute();
    Self {
      base: TokenFilterBase::new(input),
      rules: rules.into(),
      text: String::new(),
      type_name: String::new(),
    }
  }
}

impl<T: TokenStream> TokenStream for PatternTypingFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.input.get_attribute_source_mut();
    let (len, buffer) = att.char_term_buffer()?;
    self.text.clear();
    self.text.extend(&buffer[..len]);
    for rule in self.rules.iter() {
      // Reuse the output string for the first replacement. Unmatched text remains part of the
      // type.
      if rule
        .pattern
        .replace(&self.text, &rule.type_template, false, &mut self.type_name)?
      {
        att.set_type(&self.type_name)?;
        att.set_flags(rule.flags)?;
        return Ok(true);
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
    self.base.input.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.input.get_attribute_source_mut()
  }
}

impl<T: TokenStream> TokenFilter for PatternTypingFilter<T> {}
impl<T: TokenStream> Closeable for PatternTypingFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

/// A pattern, the flag bits to set on a match and a template for the new type.
#[derive(Clone, Debug)]
pub struct PatternTypingRule {
  pub pattern: Pattern,
  pub flags: i32,
  pub type_template: String,
}

impl PatternTypingRule {
  pub fn new<S: Into<String>>(pattern: Pattern, flags: i32, type_template: S) -> Self {
    Self {
      pattern,
      flags,
      type_template: type_template.into(),
    }
  }
}
