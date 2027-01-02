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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::State;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashSet;
use std::sync::Arc;

/// Emits the original token and then its type as a synonym at the same position. For example, a
/// term of type `noun` can also be indexed as `type_noun` with the prefix `type_`.
pub struct TypeAsSynonymFilter<T> {
  base: TokenFilterBase<T>,
  prefix: Option<Arc<str>>,
  ignore: Option<Arc<HashSet<String>>>,
  syn_flags_mask: i32,
  saved_token: Option<State>,
  token_type: String,
}
impl<T: TokenStream> TypeAsSynonymFilter<T> {
  /// Uses every type as a synonym without a prefix and copies all flag bits.
  pub fn new(input: T) -> Self {
    Self::with_options(input, None, None, !0)
  }
  /// Prepends `prefix` to the type text of every synonym.
  pub fn with_prefix(input: T, prefix: &str) -> Self {
    Self::with_options(input, Some(Arc::from(prefix)), None, !0)
  }
  /// Skips synonym generation for types in `ignore`. For other types, the synonym receives the
  /// optional prefix and only the original flag bits selected by `syn_flags_mask`. All original
  /// tokens pass through unchanged.
  pub fn with_options(
    mut input: T,
    prefix: Option<Arc<str>>,
    ignore: Option<Arc<HashSet<String>>>,
    syn_flags_mask: i32,
  ) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::Type,
        AttributeKey::PositionIncrement,
      ]);
    input.get_attribute_source_mut().ensure_flags_attribute();
    Self {
      base: TokenFilterBase::new(input),
      prefix,
      ignore,
      syn_flags_mask,
      saved_token: None,
      token_type: String::new(),
    }
  }
}
impl<T: TokenStream> TokenStream for TypeAsSynonymFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    // Restore the saved attributes before advancing the input. Only the text, position increment
    // and selected flags change on the synonym.
    if let Some(saved) = self.saved_token.as_ref() {
      let att = self.base.get_attribute_source_mut();
      att.restore_state(Some(saved))?;
      self.saved_token = None;
      att.set_empty()?;
      if let Some(prefix) = self.prefix.as_deref() {
        att.append_str(Some(prefix))?;
      }
      self.token_type.clear();
      self.token_type.push_str(att.type_()?);
      att.append_str(Some(&self.token_type))?;
      att.set_position_increment(0)?;
      att.set_flags(att.get_flags()? & self.syn_flags_mask)?;
      return Ok(true);
    }
    if self.base.input.increment_token()? {
      let att = self.base.get_attribute_source();
      let token_type = att.type_()?;
      if self
        .ignore
        .as_ref()
        .is_none_or(|set| !set.contains(token_type))
      {
        // Save the original state before returning control to downstream filters.
        self.saved_token = att.capture_state()?;
      }
      return Ok(true);
    }
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.saved_token = None;
    Ok(())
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
impl<T: TokenStream> TokenFilter for TypeAsSynonymFilter<T> {}
impl<T: TokenStream> Closeable for TypeAsSynonymFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
