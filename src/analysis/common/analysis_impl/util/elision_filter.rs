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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Removes [elisions](https://fr.wikipedia.org/wiki/Élision) by stripping a recognized article
/// and the first straight or curly apostrophe. For example, `l'avion` becomes `avion` when `l` is
/// an article.
pub struct ElisionFilter<T> {
  token_filter_base: TokenFilterBase<T>,
  articles: Arc<CharArraySet>,
}

impl<T: TokenStream> ElisionFilter<T> {
  /// Filters the input using the supplied set of articles.
  pub fn new(mut input: T, articles: Arc<CharArraySet>) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      token_filter_base: TokenFilterBase::new(input),
      articles,
    }
  }
}

impl<T: TokenStream> TokenStream for ElisionFilter<T> {
  type Attrs = T::Attrs;
  /// Removes a matching prefix in the term buffer while preserving the token’s offsets.
  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      let term_att = self.token_filter_base.input.get_attribute_source_mut();
      let (term_length, term_buffer) = term_att.char_term_buffer_mut()?;
      let index = term_buffer[..term_length]
        .iter()
        .position(|&ch| ch == '\'' || ch == '\u{2019}');
      // An apostrophe has been found. If the prefix is an article strip it off.
      if let Some(index) = index
        && self.articles.contains_key(term_buffer, 0, index)
      {
        term_buffer.copy_within(index + 1..term_length, 0);
        term_att.set_length(term_length - (index + 1))?;
      }
      Ok(true)
    } else {
      Ok(false)
    }
  }
  fn end(&mut self) -> Result<()> {
    self.token_filter_base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.token_filter_base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.token_filter_base.input.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.token_filter_base.input.get_attribute_source_mut()
  }
}
impl<T: TokenStream> Closeable for ElisionFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}
impl<T: TokenStream> TokenFilter for ElisionFilter<T> {}
