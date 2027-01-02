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
use crate::analysis::common::analysis_impl::boost::delimited_boost_token_filter::DelimitedBoostTokenFilter;
use crate::analysis::common::analysis_impl::boost::delimited_boost_token_filter_factory::DelimitedBoostTokenFilterFactory;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::token_stream::TokenStreamAttributes;
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::whitespace_mock_tokenizer;

#[allow(dead_code)] // for quick search
struct TestDelimitedBoostTokenFilter;
// The input resets the boost to 1.0 for each token. In particular, "over" must not inherit the
// preceding boost from "jumped".
#[test]
fn test_boosts() -> Result<()> {
  let test = "The quick|0.4 red|0.5 fox|0.2 jumped|0.1 over the lazy|0.8 brown|0.9 dogs|0.9";
  let input = whitespace_mock_tokenizer(StringReader::new(test))?;
  let mut filter =
    DelimitedBoostTokenFilter::new(input, DelimitedBoostTokenFilterFactory::DEFAULT_DELIMITER);
  assert!(
    filter
      .get_attribute_source()
      .has_attribute(AttributeKey::CharTerm)
  );
  filter.get_attribute_source_mut().ensure_boost_attribute();
  filter.reset()?;
  assert_term_equals_with_attributes("The", &mut filter, 1.0)?;
  assert_term_equals_with_attributes("quick", &mut filter, 0.4)?;
  assert_term_equals_with_attributes("red", &mut filter, 0.5)?;
  assert_term_equals_with_attributes("fox", &mut filter, 0.2)?;
  assert_term_equals_with_attributes("jumped", &mut filter, 0.1)?;
  assert_term_equals_with_attributes("over", &mut filter, 1.0)?;
  assert_term_equals_with_attributes("the", &mut filter, 1.0)?;
  assert_term_equals_with_attributes("lazy", &mut filter, 0.8)?;
  assert_term_equals_with_attributes("brown", &mut filter, 0.9)?;
  assert_term_equals_with_attributes("dogs", &mut filter, 0.9)?;
  assert!(!filter.increment_token()?);
  filter.end()?;
  filter.close()
}

// Repeat the check while requesting the boost attribute through each per-token assertion.
#[test]
fn test_next() -> Result<()> {
  let test = "The quick|0.1 red|0.2 fox|0.3 jumped|0.4 over the lazy|0.5 brown|0.6 dogs|0.6";
  let input = whitespace_mock_tokenizer(StringReader::new(test))?;
  let mut filter =
    DelimitedBoostTokenFilter::new(input, DelimitedBoostTokenFilterFactory::DEFAULT_DELIMITER);

  filter.reset()?;
  assert_term_equals("The", &mut filter, 1.0)?;
  assert_term_equals("quick", &mut filter, 0.1)?;
  assert_term_equals("red", &mut filter, 0.2)?;
  assert_term_equals("fox", &mut filter, 0.3)?;
  assert_term_equals("jumped", &mut filter, 0.4)?;
  assert_term_equals("over", &mut filter, 1.0)?;
  assert_term_equals("the", &mut filter, 1.0)?;
  assert_term_equals("lazy", &mut filter, 0.5)?;
  assert_term_equals("brown", &mut filter, 0.6)?;
  assert_term_equals("dogs", &mut filter, 0.6)?;
  assert!(!filter.increment_token()?);
  filter.end()?;
  filter.close()
}

fn assert_term_equals<S: TokenStream>(
  expected: &str,
  stream: &mut S,
  expected_value: f32,
) -> Result<()> {
  assert!(
    stream
      .get_attribute_source()
      .has_attribute(AttributeKey::CharTerm)
  );
  stream.get_attribute_source_mut().ensure_boost_attribute();
  assert_term_equals_with_attributes(expected, stream, expected_value)
}
fn assert_term_equals_with_attributes<S: TokenStream>(
  expected: &str,
  stream: &mut S,
  expected_value: f32,
) -> Result<()> {
  assert!(stream.increment_token()?);
  let att = stream.get_attribute_source();
  let (length, term) = att.char_term_buffer()?;
  assert!(term[..length].iter().copied().eq(expected.chars()));
  let actual_boost = att.get_boost()?;
  assert_eq!(actual_boost, expected_value);
  Ok(())
}
