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
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::bytes_ref::BytesRef;
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_tokenizer::MockTokenizer;
use crate::test_framework::core::util::lucene_test_case::random;

/// Wraps a whitespace tokenizer with a filter that encodes the current position
/// as `pos: XXX` in each payload. The first token and tokens at odd zero-based
/// indices have a position increment of one. All other increments are zero.
pub struct MockPayloadAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl MockPayloadAnalyzer {
  pub fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::per_field(),
    }
  }
}

impl Default for MockPayloadAnalyzer {
  fn default() -> Self {
    Self::new()
  }
}

impl Analyzer for MockPayloadAnalyzer {
  fn create_components(&self, field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::new(random());
    let filter = MockPayloadFilter::new(tokenizer, field_name);
    Ok(TokenStreamComponents::new(
      Box::new(filter) as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MockPayloadAnalyzer);

impl From<MockPayloadAnalyzer> for AnalyzerEnum {
  fn from(analyzer: MockPayloadAnalyzer) -> Self {
    AnalyzerEnum::Custom(Box::new(analyzer))
  }
}

/// Stores the position in the payload before applying the token's increment.
struct MockPayloadFilter<TS>
where
  TS: TokenStream,
{
  token_filter_base: TokenFilterBase<TS>,
  pos: i32,
  i: i32,
}

impl<TS> MockPayloadFilter<TS>
where
  TS: TokenStream,
{
  fn new(input: TS, _field_name: &str) -> Self {
    Self {
      token_filter_base: TokenFilterBase::new(input),
      pos: 0,
      i: 0,
    }
  }
}

impl<TS> crate::core::util::close::Closeable for MockPayloadFilter<TS>
where
  TS: TokenStream,
{
  fn close(&mut self) -> Result<()> {
    crate::core::util::close::Closeable::close(&mut self.token_filter_base)
  }
}

impl<TS> TokenStream for MockPayloadFilter<TS>
where
  TS: TokenStream,
{
  type Attrs = TS::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      let attr = self.token_filter_base.input.get_attribute_source_mut();
      attr.set_payload(Some(BytesRef::from_bytes(
        format!("pos: {}", self.pos).into_bytes(),
      )))?;
      let pos_incr = if self.pos == 0 || self.i % 2 == 1 {
        1
      } else {
        0
      };
      attr.set_position_increment(pos_incr)?;
      self.pos += pos_incr;
      self.i += 1;
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn end(&mut self) -> Result<()> {
    self.token_filter_base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()?;
    self.i = 0;
    self.pos = 0;
    Ok(())
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.token_filter_base.input.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.token_filter_base.input.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.token_filter_base.input.get_attribute_source_mut()
  }
}

impl<TS> TokenFilter for MockPayloadFilter<TS> where TS: TokenStream {}
