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
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Repairs decreasing start offsets and ends that precede the corrected start.
pub struct FixBrokenOffsetsFilter<T> {
  base: TokenFilterBase<T>,
  last_start_offset: i32,
}
impl<T: TokenStream> FixBrokenOffsetsFilter<T> {
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Offset]);
    Self {
      base: TokenFilterBase::new(input),
      last_start_offset: 0,
    }
  }

  fn fix_offsets(&mut self) -> Result<()> {
    let att = self.base.get_attribute_source_mut();
    let mut start_offset = att.start_offset()?;
    let mut end_offset = att.end_offset()?;
    if start_offset < self.last_start_offset {
      start_offset = self.last_start_offset;
    }
    if end_offset < start_offset {
      end_offset = start_offset;
    }
    att.set_offset(start_offset, end_offset)?;
    self.last_start_offset = start_offset;
    Ok(())
  }
}
impl<T: TokenStream> TokenStream for FixBrokenOffsetsFilter<T> {
  type Attrs = T::Attrs;
  #[inline]
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    self.fix_offsets()?;
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    self.fix_offsets()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.last_start_offset = 0;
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
impl<T: TokenStream> TokenFilter for FixBrokenOffsetsFilter<T> {}
impl<T: TokenStream> Closeable for FixBrokenOffsetsFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
