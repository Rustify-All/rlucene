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
use super::k_stemmer::KStemmer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Applies the Krovetz stemmer to non-keyword terms.
pub struct KStemFilter<T> {
  base: TokenFilterBase<T>,
  stemmer: KStemmer,
}
impl<T: TokenStream> KStemFilter<T> {
  pub fn new(mut input: T) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    att.ensure_keyword_attribute();
    Self {
      base: TokenFilterBase::new(input),
      stemmer: KStemmer::new(),
    }
  }
}
impl<T: TokenStream> TokenStream for KStemFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (len, term) = att.char_term_buffer()?;
    if !att.is_keyword()? && self.stemmer.stem(term, len) {
      let stem = self.stemmer.as_char_sequence();
      att.copy_buffer(stem, 0, stem.len())?;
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
impl<T: TokenStream> TokenFilter for KStemFilter<T> {}
impl<T: TokenStream> Closeable for KStemFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
