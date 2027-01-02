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
use super::scandinavian_normalizer::ScandinavianNormalizer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Normalizes Swedish, Danish and Norwegian variants to `å`, `æ` and `ø`. For example,
/// `räksmörgås` and `raeksmoergaas` both become `ræksmørgås`. A plain `raksmorgas` stays
/// distinct. Use
/// [`ScandinavianFoldingFilter`](super::scandinavian_folding_filter::ScandinavianFoldingFilter)
/// when those spellings should also match.
pub struct ScandinavianNormalizationFilter<T> {
  base: TokenFilterBase<T>,
  normalizer: ScandinavianNormalizer,
}
impl<T: TokenStream> ScandinavianNormalizationFilter<T> {
  /// Enables every digraph in [`ScandinavianNormalizer::ALL_FOLDINGS`].
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
      normalizer: ScandinavianNormalizer::new(ScandinavianNormalizer::ALL_FOLDINGS),
    }
  }
}
impl<T: TokenStream> TokenStream for ScandinavianNormalizationFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (length, buffer) = att.char_term_buffer_mut()?;
    let length = self.normalizer.process_token(buffer, length);
    att.set_length(length)?;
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
impl<T: TokenStream> TokenFilter for ScandinavianNormalizationFilter<T> {}
impl<T: TokenStream> Closeable for ScandinavianNormalizationFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
