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
use crate::analysis::common::analysis_impl::payloads::type_as_payload_token_filter::TypeAsPayloadTokenFilter;
use crate::core::analysis::character::Character;
use crate::core::analysis::reader::{ReaderEnum, StringReader};
use crate::core::analysis::token_filter::TokenFilterBase;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::whitespace_mock_tokenizer;

#[allow(dead_code)] // for quick search
struct TestTypeAsPayloadTokenFilter;
// Decoding the payload as UTF-8 must reproduce the token type supplied by the preceding filter.
#[test]
fn test() -> Result<()> {
  let test = "The quick red fox jumped over the lazy brown dogs";
  let input = whitespace_mock_tokenizer(StringReader::new(test))?;
  let mut nptf = TypeAsPayloadTokenFilter::new(WordTokenFilter::new(input));
  let mut count = 0;
  let att = nptf.get_attribute_source();
  assert!(att.has_attribute(AttributeKey::CharTerm));
  assert!(att.has_attribute(AttributeKey::Type));
  assert!(att.has_attribute(AttributeKey::Payload));
  nptf.reset()?;
  while nptf.increment_token()? {
    let att = nptf.get_attribute_source();
    assert_eq!(
      att.type_()?,
      Character::to_upper_case(att.buffer()?[0]).to_string()
    );
    let pay = att.get_payload()?.expect("payload");
    let payload_type = pay.utf8_to_string()?;
    assert_eq!(payload_type, att.type_()?);
    count += 1;
  }
  assert_eq!(10, count);
  Ok(())
}

struct WordTokenFilter<T> {
  base: TokenFilterBase<T>,
}
impl<T: TokenStream> WordTokenFilter<T> {
  fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::Type]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}
impl<T: TokenStream> TokenStream for WordTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.base.input.increment_token()? {
      let att = self.base.get_attribute_source_mut();
      let first = Character::to_upper_case(att.buffer()?[0]);
      att.set_type(first.encode_utf8(&mut [0; 4]))?;
      return Ok(true);
    }
    Ok(false)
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

impl<T: TokenStream> Closeable for WordTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
