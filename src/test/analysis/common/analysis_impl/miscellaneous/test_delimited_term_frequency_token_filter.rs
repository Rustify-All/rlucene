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
use crate::analysis::common::analysis_impl::miscellaneous::delimited_term_frequency_token_filter::DelimitedTermFrequencyTokenFilter;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestDelimitedTermFrequencyTokenFilter;

// A leading zero in the frequency suffix is accepted as part of a decimal integer.
#[test]
fn test_term_frequency() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer
    .set_reader("The quick|40 red|4 fox|06 jumped|1 over the lazy|2 brown|123 dogs|1024".into())?;
  let mut filter = DelimitedTermFrequencyTokenFilter::new(tokenizer);
  filter.reset()?;
  assert_term_equals("The", &mut filter, 1)?;
  assert_term_equals("quick", &mut filter, 40)?;
  assert_term_equals("red", &mut filter, 4)?;
  assert_term_equals("fox", &mut filter, 6)?;
  assert_term_equals("jumped", &mut filter, 1)?;
  assert_term_equals("over", &mut filter, 1)?;
  assert_term_equals("the", &mut filter, 1)?;
  assert_term_equals("lazy", &mut filter, 2)?;
  assert_term_equals("brown", &mut filter, 123)?;
  assert_term_equals("dogs", &mut filter, 1024)?;
  assert!(!filter.increment_token()?);
  filter.end()?;
  filter.close()
}

// The suffix parses as an integer, but the term frequency attribute requires a positive value.
#[test]
fn test_invalid_negative_tf() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("foo bar|-20".into())?;
  let mut filter = DelimitedTermFrequencyTokenFilter::new(tokenizer);
  filter.reset()?;
  assert_term_equals("foo", &mut filter, 1)?;
  let error = filter
    .increment_token()
    .expect_err("negative term frequency");
  let LuceneErrorKind::IllegalArgument(cause) = error.kind() else {
    panic!("{error}")
  };
  assert_eq!(
    cause.to_string(),
    "Term frequency must be 1 or greater; got -20"
  );
  Ok(())
}

// A fractional suffix fails during integer parsing.
#[test]
fn test_invalid_float_tf() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("foo bar|1.2".into())?;
  let mut filter = DelimitedTermFrequencyTokenFilter::new(tokenizer);
  filter.reset()?;
  assert_term_equals("foo", &mut filter, 1)?;
  let error = filter
    .increment_token()
    .expect_err("floating-point term frequency");
  assert!(matches!(error.kind(), LuceneErrorKind::NumberFormat(_)));
  Ok(())
}

fn assert_term_equals<T: TokenStream>(
  expected: &str,
  stream: &mut T,
  expected_tf: i32,
) -> Result<()> {
  assert!(stream.increment_token()?);
  let att = stream.get_attribute_source();
  assert_eq!(
    expected,
    att.buffer()?[..att.length()?].iter().collect::<String>()
  );
  assert_eq!(expected_tf, att.get_term_frequency()?);
  Ok(())
}
