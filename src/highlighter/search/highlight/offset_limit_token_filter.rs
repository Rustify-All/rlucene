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
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Limits the number of tokens during indexing by adding up the lengths of their offset ranges.
pub struct OffsetLimitTokenFilter<TS> {
  token_filter_base: TokenFilterBase<TS>,
  offset_count: i32,
  offset_limit: i32,
}

impl<TS: TokenStream> OffsetLimitTokenFilter<TS> {
  pub fn new(input: TS, offset_limit: i32) -> Self {
    Self {
      token_filter_base: TokenFilterBase::new(input),
      offset_count: 0,
      offset_limit,
    }
  }
}

impl<TS: TokenStream> TokenStream for OffsetLimitTokenFilter<TS> {
  type Attrs = TS::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    if self.offset_count < self.offset_limit && self.token_filter_base.input.increment_token()? {
      let offset_attrib = self.get_attribute_source();
      let offset_length = offset_attrib.end_offset()? - offset_attrib.start_offset()?;
      self.offset_count = self.offset_count.wrapping_add(offset_length);
      return Ok(true);
    }
    Ok(false)
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()?;
    self.offset_count = 0;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.token_filter_base.end()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.token_filter_base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.token_filter_base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.token_filter_base.get_attribute_source_mut()
  }
}

impl<TS: TokenStream> TokenFilter for OffsetLimitTokenFilter<TS> {}

impl<TS: TokenStream> Closeable for OffsetLimitTokenFilter<TS> {
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}
