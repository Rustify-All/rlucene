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
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Simplified version of the analysis-common filter that keeps tokens whose
/// start offsets do not exceed the limit, without depending on analysis-common.
pub struct LimitTokenOffsetFilter<TS> {
  token_filter_base: TokenFilterBase<TS>,
  max_start_offset: i32,
}

impl<TS: TokenStream> LimitTokenOffsetFilter<TS> {
  pub(super) fn new(mut input: TS, max_start_offset: i32) -> Result<Self> {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Offset]);
    if max_start_offset < 0 {
      return Err(LuceneError::illegal_argument(
        "maxStartOffset must be >= zero",
      ));
    }
    Ok(Self {
      token_filter_base: TokenFilterBase::new(input),
      max_start_offset,
    })
  }
}

impl<TS: TokenStream> TokenStream for LimitTokenOffsetFilter<TS> {
  type Attrs = TS::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    if !self.token_filter_base.input.increment_token()? {
      return Ok(false);
    }
    Ok(self.get_attribute_source().start_offset()? <= self.max_start_offset)
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()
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

impl<TS: TokenStream> TokenFilter for LimitTokenOffsetFilter<TS> {}

impl<TS: TokenStream> Closeable for LimitTokenOffsetFilter<TS> {
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}
