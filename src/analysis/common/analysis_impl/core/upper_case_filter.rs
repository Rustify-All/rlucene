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
use crate::core::analysis::character_utils::CharacterUtils;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
/// Normalizes token text to uppercase using simple Unicode mappings. Different lowercase
/// characters may share an uppercase form, so this can lose distinctions. Use it when uppercase
/// terms are required. For general search matching, prefer `LowerCaseFilter`.
pub struct UpperCaseFilter<TS> {
  pub(crate) token_filter_base: TokenFilterBase<TS>,
}
impl<TS: TokenStream> UpperCaseFilter<TS> {
  /// Create a new `UpperCaseFilter` that normalizes token text to upper case.
  ///
  /// # Parameters
  ///
  /// - `input` is the [`TokenStream`] to filter.
  pub fn new(mut input: TS) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    let token_filter_base = TokenFilterBase::new(input);
    Self { token_filter_base }
  }
}

impl<TS> Closeable for UpperCaseFilter<TS>
where
  TS: TokenStream,
{
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}

impl<TS> TokenStream for UpperCaseFilter<TS>
where
  TS: TokenStream,
{
  type Attrs = TS::Attrs;

  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      let (length, buffer) = self.get_attribute_source_mut().char_term_buffer_mut()?;
      CharacterUtils::get_upper_case(buffer, 0, length);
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

impl<TS> TokenFilter for UpperCaseFilter<TS> where TS: TokenStream {}
