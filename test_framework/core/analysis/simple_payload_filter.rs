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
use crate::core::index::bytes_ref::BytesRef;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Encodes the zero-based token count as payload bytes (`pos: 0`, `pos: 1`,
/// and so on). Each token advances the counter once, regardless of its
/// position increment. Resetting the stream restarts the count.
pub struct SimplePayloadFilter<TS> {
  pos: i32,
  token_filter_base: TokenFilterBase<TS>,
}

impl<TS: TokenStream<Attrs = Attributes>> SimplePayloadFilter<TS> {
  pub fn new(mut input: TS) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Payload, AttributeKey::CharTerm]);
    Self {
      pos: 0,
      token_filter_base: TokenFilterBase::new(input),
    }
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenStream for SimplePayloadFilter<TS> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      self
        .token_filter_base
        .get_attribute_source_mut()
        .set_payload(Some(BytesRef::from_bytes(
          format!("pos: {}", self.pos).into_bytes(),
        )))?;
      self.pos = self.pos.wrapping_add(1);
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()?;
    self.pos = 0;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.token_filter_base.end()
  }

  fn set_reader(&mut self, reader: ReaderEnum) -> Result<()> {
    self.token_filter_base.set_reader(reader)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.token_filter_base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.token_filter_base.get_attribute_source_mut()
  }
}

impl<TS: TokenStream<Attrs = Attributes>> Closeable for SimplePayloadFilter<TS> {
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenFilter for SimplePayloadFilter<TS> {}
