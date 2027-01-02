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
use super::english_minimal_stemmer::EnglishMinimalStemmer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Applies minimal English plural stemming to non-keyword terms.
pub struct EnglishMinimalStemFilter<T> {
  base: TokenFilterBase<T>,
  stemmer: EnglishMinimalStemmer,
}
impl<T: TokenStream> EnglishMinimalStemFilter<T> {
  pub fn new(mut input: T) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    att.ensure_keyword_attribute();
    Self {
      base: TokenFilterBase::new(input),
      stemmer: EnglishMinimalStemmer,
    }
  }
}
impl<T: TokenStream> TokenStream for EnglishMinimalStemFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.base.input.increment_token()? {
      let att = self.base.get_attribute_source_mut();
      if !att.is_keyword()? {
        let (len, buffer) = att.char_term_buffer_mut()?;
        let new_len = self.stemmer.stem(buffer, len);
        att.set_length(new_len)?;
      }
      Ok(true)
    } else {
      Ok(false)
    }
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
impl<T: TokenStream> TokenFilter for EnglishMinimalStemFilter<T> {}
impl<T: TokenStream> Closeable for EnglishMinimalStemFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
