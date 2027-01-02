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
use crate::analysis::common::analysis_impl::payloads::delimited_payload_token_filter::DEFAULT_DELIMITER;
use crate::analysis::common::analysis_impl::payloads::delimited_payload_token_filter::DelimitedPayloadTokenFilter;
use crate::analysis::common::analysis_impl::payloads::float_encoder::FloatEncoder;
use crate::analysis::common::analysis_impl::payloads::identity_encoder::IdentityEncoder;
use crate::analysis::common::analysis_impl::payloads::integer_encoder::IntegerEncoder;
use crate::analysis::common::analysis_impl::payloads::payload_helper::PayloadHelper;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::token_stream::TokenStreamAttributes;
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::whitespace_mock_tokenizer;

#[allow(dead_code)] // for quick search
struct TestDelimitedPayloadTokenFilter;
// The identity encoder stores each tag as UTF-8. Untagged words between tagged tokens must have
// no payload.
#[test]
fn test_payloads() -> Result<()> {
  let test = "The quick|JJ red|JJ fox|NN jumped|VB over the lazy|JJ brown|JJ dogs|NN";
  let input = whitespace_mock_tokenizer(StringReader::new(test))?;
  let mut filter =
    DelimitedPayloadTokenFilter::new(input, DEFAULT_DELIMITER, IdentityEncoder::new());
  assert!(
    filter
      .get_attribute_source()
      .has_attribute(AttributeKey::CharTerm)
  );
  assert!(
    filter
      .get_attribute_source()
      .has_attribute(AttributeKey::Payload)
  );
  filter.reset()?;
  assert_term_equals_with_attributes("The", &mut filter, None)?;
  assert_term_equals_with_attributes("quick", &mut filter, Some(b"JJ"))?;
  assert_term_equals_with_attributes("red", &mut filter, Some(b"JJ"))?;
  assert_term_equals_with_attributes("fox", &mut filter, Some(b"NN"))?;
  assert_term_equals_with_attributes("jumped", &mut filter, Some(b"VB"))?;
  assert_term_equals_with_attributes("over", &mut filter, None)?;
  assert_term_equals_with_attributes("the", &mut filter, None)?;
  assert_term_equals_with_attributes("lazy", &mut filter, Some(b"JJ"))?;
  assert_term_equals_with_attributes("brown", &mut filter, Some(b"JJ"))?;
  assert_term_equals_with_attributes("dogs", &mut filter, Some(b"NN"))?;
  assert!(!filter.increment_token()?);
  filter.end()?;
  filter.close()
}

#[test]
fn test_next() -> Result<()> {
  let test = "The quick|JJ red|JJ fox|NN jumped|VB over the lazy|JJ brown|JJ dogs|NN";
  let input = whitespace_mock_tokenizer(StringReader::new(test))?;
  let mut filter =
    DelimitedPayloadTokenFilter::new(input, DEFAULT_DELIMITER, IdentityEncoder::new());

  filter.reset()?;
  assert_term_equals("The", &mut filter, None)?;
  assert_term_equals("quick", &mut filter, Some(b"JJ"))?;
  assert_term_equals("red", &mut filter, Some(b"JJ"))?;
  assert_term_equals("fox", &mut filter, Some(b"NN"))?;
  assert_term_equals("jumped", &mut filter, Some(b"VB"))?;
  assert_term_equals("over", &mut filter, None)?;
  assert_term_equals("the", &mut filter, None)?;
  assert_term_equals("lazy", &mut filter, Some(b"JJ"))?;
  assert_term_equals("brown", &mut filter, Some(b"JJ"))?;
  assert_term_equals("dogs", &mut filter, Some(b"NN"))?;
  assert!(!filter.increment_token()?);
  filter.end()?;
  filter.close()
}

// Check the four encoded bytes for both decimal fractions and whole numbers written without a
// decimal point.
#[test]
fn test_float_encoding() -> Result<()> {
  let test = "The quick|1.0 red|2.0 fox|3.5 jumped|0.5 over the lazy|5 brown|99.3 dogs|83.7";
  let input = whitespace_mock_tokenizer(StringReader::new(test))?;
  let mut filter = DelimitedPayloadTokenFilter::new(input, '|', FloatEncoder);
  assert!(
    filter
      .get_attribute_source()
      .has_attribute(AttributeKey::CharTerm)
  );
  assert!(
    filter
      .get_attribute_source()
      .has_attribute(AttributeKey::Payload)
  );
  filter.reset()?;
  assert_term_equals_with_attributes("The", &mut filter, None)?;
  assert_term_equals_with_attributes(
    "quick",
    &mut filter,
    Some(&PayloadHelper::encode_float(1.0)),
  )?;
  assert_term_equals_with_attributes("red", &mut filter, Some(&PayloadHelper::encode_float(2.0)))?;
  assert_term_equals_with_attributes("fox", &mut filter, Some(&PayloadHelper::encode_float(3.5)))?;
  assert_term_equals_with_attributes(
    "jumped",
    &mut filter,
    Some(&PayloadHelper::encode_float(0.5)),
  )?;
  assert_term_equals_with_attributes("over", &mut filter, None)?;
  assert_term_equals_with_attributes("the", &mut filter, None)?;
  assert_term_equals_with_attributes("lazy", &mut filter, Some(&PayloadHelper::encode_float(5.0)))?;
  assert_term_equals_with_attributes(
    "brown",
    &mut filter,
    Some(&PayloadHelper::encode_float(99.3)),
  )?;
  assert_term_equals_with_attributes(
    "dogs",
    &mut filter,
    Some(&PayloadHelper::encode_float(83.7)),
  )?;
  assert!(!filter.increment_token()?);
  filter.end()?;
  filter.close()
}

// Compare each integer payload with the big-endian bytes of its expected value.
#[test]
fn test_int_encoding() -> Result<()> {
  let test = "The quick|1 red|2 fox|3 jumped over the lazy|5 brown|99 dogs|83";
  let input = whitespace_mock_tokenizer(StringReader::new(test))?;
  let mut filter = DelimitedPayloadTokenFilter::new(input, '|', IntegerEncoder);
  assert!(
    filter
      .get_attribute_source()
      .has_attribute(AttributeKey::CharTerm)
  );
  assert!(
    filter
      .get_attribute_source()
      .has_attribute(AttributeKey::Payload)
  );
  filter.reset()?;
  assert_term_equals_with_attributes("The", &mut filter, None)?;
  assert_term_equals_with_attributes("quick", &mut filter, Some(&PayloadHelper::encode_int(1)))?;
  assert_term_equals_with_attributes("red", &mut filter, Some(&PayloadHelper::encode_int(2)))?;
  assert_term_equals_with_attributes("fox", &mut filter, Some(&PayloadHelper::encode_int(3)))?;
  assert_term_equals_with_attributes("jumped", &mut filter, None)?;
  assert_term_equals_with_attributes("over", &mut filter, None)?;
  assert_term_equals_with_attributes("the", &mut filter, None)?;
  assert_term_equals_with_attributes("lazy", &mut filter, Some(&PayloadHelper::encode_int(5)))?;
  assert_term_equals_with_attributes("brown", &mut filter, Some(&PayloadHelper::encode_int(99)))?;
  assert_term_equals_with_attributes("dogs", &mut filter, Some(&PayloadHelper::encode_int(83)))?;
  assert!(!filter.increment_token()?);
  filter.end()?;
  filter.close()
}

fn assert_term_equals<S: TokenStream>(
  expected: &str,
  stream: &mut S,
  expected_value: Option<&[u8]>,
) -> Result<()> {
  assert!(
    stream
      .get_attribute_source()
      .has_attribute(AttributeKey::CharTerm)
  );
  assert!(
    stream
      .get_attribute_source()
      .has_attribute(AttributeKey::Payload)
  );
  assert_term_equals_with_attributes(expected, stream, expected_value)
}
fn assert_term_equals_with_attributes<S: TokenStream>(
  expected: &str,
  stream: &mut S,
  expected_value: Option<&[u8]>,
) -> Result<()> {
  assert!(stream.increment_token()?);
  let att = stream.get_attribute_source();
  let (length, term) = att.char_term_buffer()?;
  assert!(term[..length].iter().copied().eq(expected.chars()));
  if let Some(payload) = att.get_payload()? {
    let expected = expected_value.expect("unexpected payload");
    // Compare only the active byte range, which can start partway through the backing buffer.
    assert_eq!(payload.length, expected.len());
    for (i, &byte) in expected.iter().enumerate() {
      assert_eq!(byte, payload.bytes[payload.offset + i]);
    }
  } else {
    assert!(expected_value.is_none());
  }
  Ok(())
}
