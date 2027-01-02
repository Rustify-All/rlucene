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
use crate::core::index::BytesRef;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Copies the UTF-8 bytes of the token type into the payload. An empty type leaves any existing
/// payload unchanged.
pub struct TypeAsPayloadTokenFilter<T> {
  base: TokenFilterBase<T>,
}
impl<T: TokenStream> TypeAsPayloadTokenFilter<T> {
  /// Wraps `input` and registers the type and payload attributes.
  pub fn new(mut input: T) -> Self {
    let att = input.get_attribute_source_mut();
    att.ensure_payload_attribute();
    att.ensure_packed_token_attributes(&[AttributeKey::Type]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}
impl<T: TokenStream> TokenStream for TypeAsPayloadTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let token_type = att.type_()?;
    if !token_type.is_empty() {
      let payload = BytesRef::from_string(token_type);
      att.set_payload(Some(payload))?;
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
impl<T: TokenStream> TokenFilter for TypeAsPayloadTokenFilter<T> {}
impl<T: TokenStream> Closeable for TypeAsPayloadTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
