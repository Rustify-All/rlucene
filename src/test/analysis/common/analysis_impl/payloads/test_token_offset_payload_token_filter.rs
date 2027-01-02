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
use crate::analysis::common::analysis_impl::payloads::payload_helper::PayloadHelper;
use crate::analysis::common::analysis_impl::payloads::token_offset_payload_token_filter::TokenOffsetPayloadTokenFilter;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::whitespace_mock_tokenizer;

#[allow(dead_code)] // for quick search
struct TestTokenOffsetPayloadTokenFilter;
// Read the two big-endian integers independently and compare them with the current token offsets.
#[test]
fn test() -> Result<()> {
  let test = "The quick red fox jumped over the lazy brown dogs";
  let input = whitespace_mock_tokenizer(StringReader::new(test))?;
  let mut nptf = TokenOffsetPayloadTokenFilter::new(input);
  let mut count = 0;
  let att = nptf.get_attribute_source();
  assert!(att.has_attribute(AttributeKey::Payload));
  assert!(att.has_attribute(AttributeKey::Offset));
  nptf.reset()?;
  while nptf.increment_token()? {
    let att = nptf.get_attribute_source();
    let pay = att.get_payload()?.expect("payload");
    let data = &pay.bytes;
    let start = PayloadHelper::decode_int(data, 0)?;
    assert_eq!(start, att.start_offset()?);
    let end = PayloadHelper::decode_int(data, 4)?;
    assert_eq!(end, att.end_offset()?);
    count += 1;
  }
  assert_eq!(10, count);
  Ok(())
}
