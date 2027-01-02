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
use crate::analysis::common::analysis_impl::payloads::numeric_payload_token_filter::NumericPayloadTokenFilter;
use crate::analysis::common::analysis_impl::payloads::payload_helper::PayloadHelper;
use crate::core::analysis::reader::{ReaderEnum, StringReader};
use crate::core::analysis::token_filter::TokenFilterBase;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::new_attribute_factory;
use crate::test_framework::core::analysis::mock_tokenizer::{
  DEFAULT_MAX_TOKEN_LENGTH, MockTokenizer, WHITESPACE,
};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestNumericPayloadTokenFilter;
#[test]
fn test() -> Result<()> {
  let test = "The quick red fox jumped over the lazy brown dogs";
  let mut input = MockTokenizer::with_automaton_and_att(
    random(),
    new_attribute_factory()?,
    WHITESPACE.clone(),
    false,
    DEFAULT_MAX_TOKEN_LENGTH,
  );
  input.set_reader(StringReader::new(test).into())?;
  // Only "dogs" receives type D from the upstream filter. Use that type to select the numeric
  // payload.
  let mut nptf = NumericPayloadTokenFilter::new(WordTokenFilter::new(input), 3.0, "D".to_owned());
  let mut seen_dogs = false;
  let att = nptf.get_attribute_source();
  assert!(att.has_attribute(AttributeKey::CharTerm));
  assert!(att.has_attribute(AttributeKey::Type));
  assert!(att.has_attribute(AttributeKey::Payload));
  nptf.reset()?;
  while nptf.increment_token()? {
    let att = nptf.get_attribute_source();
    let (len, term) = att.char_term_buffer()?;
    if term[..len].iter().copied().eq("dogs".chars()) {
      seen_dogs = true;
      assert_eq!("D", att.type_()?);
      let pay = att.get_payload()?.expect("payload");
      // These assertions establish that the payload fills the whole buffer, so decoding at byte
      // zero is valid for this encoder.
      let bytes = &pay.bytes;
      assert_eq!(bytes.len(), pay.length);
      assert_eq!(0, pay.offset);
      assert_eq!(3.0, PayloadHelper::decode_float(bytes)?);
    } else {
      assert_eq!("word", att.type_()?);
    }
  }
  assert!(seen_dogs);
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
      let (len, term) = att.char_term_buffer()?;
      if term[..len].iter().copied().eq("dogs".chars()) {
        att.set_type("D")?;
      }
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
