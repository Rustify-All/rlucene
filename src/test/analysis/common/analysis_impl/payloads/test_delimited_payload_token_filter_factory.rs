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
use crate::analysis::common::analysis_impl::payloads::delimited_payload_token_filter_factory::DelimitedPayloadTokenFilterFactory;
use crate::analysis::common::analysis_impl::payloads::payload_helper::PayloadHelper;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::token_stream::TokenStreamAttributes;
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::whitespace_mock_tokenizer;

#[allow(dead_code)] // for quick search
struct TestDelimitedPayloadTokenFilterFactory;
#[test]
fn test_encoder() -> Result<()> {
  let reader = StringReader::new("the|0.1 quick|0.1 red|0.1");
  let input = whitespace_mock_tokenizer(reader)?;
  let mut stream = token_filter_factory(
    DelimitedPayloadTokenFilterFactory::new_float,
    &["encoder", "float"],
  )?
  .create(input);
  stream.reset()?;
  while stream.increment_token()? {
    let att = stream.get_attribute_source();
    assert!(att.has_attribute(AttributeKey::Payload));
    let payload = att.get_payload()?.expect("payload");
    let pay_float = PayloadHelper::decode_float(&payload.bytes)?;
    assert_eq!(0.1, pay_float);
  }
  stream.end()?;
  stream.close()
}

// The configured asterisk replaces the default separator. The suffix still decodes to the same
// floating-point value.
#[test]
fn test_delim() -> Result<()> {
  let reader = StringReader::new("the*0.1 quick*0.1 red*0.1");
  let input = whitespace_mock_tokenizer(reader)?;
  let mut stream = token_filter_factory(
    DelimitedPayloadTokenFilterFactory::new_float,
    &["encoder", "float", "delimiter", "*"],
  )?
  .create(input);
  stream.reset()?;
  while stream.increment_token()? {
    let att = stream.get_attribute_source();
    assert!(att.has_attribute(AttributeKey::Payload));
    let payload = att.get_payload()?.expect("payload");
    let pay_float = PayloadHelper::decode_float(&payload.bytes)?;
    assert_eq!(0.1, pay_float);
  }
  stream.end()?;
  stream.close()
}

// An unknown setting must fail during factory construction, before encoder selection.
#[test]
fn test_bogus_arguments() {
  let expected = token_filter_factory(
    DelimitedPayloadTokenFilterFactory::new_float,
    &["encoder", "float", "bogusArg", "bogusValue"],
  )
  .expect_err("bogus argument");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
}
