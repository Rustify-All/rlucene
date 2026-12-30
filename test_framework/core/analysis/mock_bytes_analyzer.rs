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
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_attributes::packed_token_and_binary::BinaryTokenStreamAttributeImpl;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{
  AnalyzerTokenStreams, NormalizeTokenStream, TokenStream,
};
use crate::core::index::BytesRef;
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, MockTokenizer};
use crate::test_framework::core::util::lucene_test_case::random;

/// Analyzer for testing that encodes terms as UTF-16LE bytes.
#[derive(Default)]
pub struct MockBytesAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl MockBytesAnalyzer {
  pub fn new() -> Self {
    Self::default()
  }
}

impl Analyzer for MockBytesAnalyzer {
  fn create_components(&self, field_name: &str) -> Result<TokenStreamComponents> {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
    *tokenizer.get_attribute_source_mut() = self.attribute_factory(field_name);
    let stream = AnalyzerTokenStreams::Custom(Box::new(Utf16TermFilter::new(tokenizer)));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn attribute_factory(&self, _field_name: &str) -> Attributes {
    BinaryTokenStreamAttributeImpl::new()
      .expect("binary term attributes")
      .into()
  }

  fn normalize_from_ts(
    &self,
    _field_name: &str,
    input: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> =
      Box::new(Utf16TermFilter::new(input));
    Ok(stream.into())
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MockBytesAnalyzer);

struct Utf16TermFilter<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream<Attrs = Attributes>> Utf16TermFilter<T> {
  fn new(input: T) -> Self {
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}

impl<T: TokenStream<Attrs = Attributes>> Closeable for Utf16TermFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for Utf16TermFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let attributes = self.base.get_attribute_source_mut();
    let term = &attributes.buffer()?[..attributes.length()?];
    let mut bytes = Vec::with_capacity(term.len() * 2);
    let mut encoded = [0; 2];
    for &ch in term {
      for &unit in ch.encode_utf16(&mut encoded).iter() {
        bytes.extend(unit.to_le_bytes());
      }
    }
    attributes.set_bytes_ref(Some(BytesRef::from_bytes(bytes)))?;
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

  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for Utf16TermFilter<T> {}
