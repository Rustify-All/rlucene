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
use crate::core::analysis::token_filter::TokenFilterBase;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Marks terms for downstream filters that honor the keyword attribute. Every input token is
/// emitted. Multiple markers can protect the union of their matches because a failed match leaves
/// any earlier mark intact.
pub struct KeywordMarkerFilter<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream> KeywordMarkerFilter<T> {
  /// Registers the keyword attribute before the concrete marker adds its term attribute.
  pub fn new(mut input: T) -> Self {
    input.get_attribute_source_mut().ensure_keyword_attribute();
    Self {
      base: TokenFilterBase::new(input),
    }
  }

  /// Tests only the current token. A previous marker may already have set its keyword flag.
  #[inline]
  pub fn increment_token<F: FnOnce(&T::Attrs) -> Result<bool>>(
    &mut self,
    is_keyword: F,
  ) -> Result<bool> {
    if self.base.input.increment_token()? {
      let att = self.base.get_attribute_source_mut();
      if is_keyword(att)? {
        att.set_keyword(true)?;
      }
      return Ok(true);
    }
    Ok(false)
  }

  /// Borrows the stream that supplies the current token.
  pub fn input(&self) -> &T {
    &self.base.input
  }

  /// Borrows the input so a marker can request attributes or install a reader.
  pub fn input_mut(&mut self) -> &mut T {
    &mut self.base.input
  }

  /// Resets the input before consuming another stream.
  pub fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  /// Delegates final offsets and positions to the input.
  pub fn end(&mut self) -> Result<()> {
    self.base.end()
  }
}

impl<T: TokenStream> Closeable for KeywordMarkerFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
