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
use crate::analysis::common::analysis_impl::core::decimal_digit_filter::DecimalDigitFilter;
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::character::Character;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{at_least, random, random_multiplier};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::sync::{Arc, LazyLock};

struct TestDecimalDigitFilter {
  tokenized: Arc<DigitAnalyzer<false>>,
  keyword: DigitAnalyzer<true>,
}

static DECIMAL_DIGIT_CODEPOINTS: LazyLock<SparseFixedBitSet> =
  LazyLock::new(|| init_decimal_digit_codepoints().expect("decimal digit set"));

fn init_decimal_digit_codepoints() -> Result<SparseFixedBitSet> {
  let mut digits = SparseFixedBitSet::new(char::MAX as usize)?;
  for codepoint in 0..char::MAX as u32 {
    if char::from_u32(codepoint).is_some_and(Character::is_digit) {
      digits.set(codepoint as usize)?;
    }
  }
  assert!(digits.cardinality() > 0);
  Ok(digits)
}

impl TestDecimalDigitFilter {
  fn set_up() -> Self {
    LazyLock::force(&DECIMAL_DIGIT_CODEPOINTS);
    let tokenized = Arc::new(DigitAnalyzer {
      stored_value: AnalyzerStoredValue::new(),
    });
    let keyword = DigitAnalyzer {
      stored_value: AnalyzerStoredValue::new(),
    };
    Self { tokenized, keyword }
  }

  fn tear_down(mut self) -> Result<()> {
    Arc::into_inner(self.tokenized)
      .expect("released analyzer")
      .close()?;
    self.keyword.close()
  }
}

// Normalize decimal digits to the corresponding ASCII digits.
#[test]
fn test_simple() -> Result<()> {
  let fixture = TestDecimalDigitFilter::set_up();
  check_one_term(&mut random(), &fixture.tokenized, "١٢٣٤", "1234")?;
  fixture.tear_down()
}

// Check digit normalization outside the BMP.
#[test]
fn test_double_struck() -> Result<()> {
  let fixture = TestDecimalDigitFilter::set_up();
  // MATHEMATICAL DOUBLE-STRUCK DIGIT ... 1, 9, 8, 4
  let input = "𝟙 𝟡 𝟠 𝟜";
  let expected = "1 9 8 4";
  let mut rng = random();
  check_one_term(&mut rng, &fixture.keyword, input, expected)?;
  check_one_term(
    &mut rng,
    &fixture.keyword,
    &input.replace(' ', ""),
    &expected.replace(' ', ""),
  )?;
  fixture.tear_down()
}

// Mix sequences of decimal digits with random simple text.
#[test]
fn test_random_sequences() -> Result<()> {
  let fixture = TestDecimalDigitFilter::set_up();
  let mut rng = random();
  // Random strings containing a sequence of decimal digits.
  let num_iters = at_least(&mut rng, 5);
  for _ in 0..num_iters {
    let num_digits = at_least(&mut rng, 20);
    let mut expected = String::new();
    let mut actual = String::new();
    for _ in 0..num_digits {
      // Increased odds of a zero length prefix.
      let prefix = if rng.random() {
        String::new()
      } else {
        TestUtil::random_simple_string(&mut rng)
      };
      expected.push_str(&prefix);
      actual.push_str(&prefix);
      let codepoint = get_random_decimal_digit(&mut rng)?;
      let value = Character::get_numeric_value(codepoint);
      assert!(value <= 9);
      expected.push(char::from(b'0' + value));
      actual.push(codepoint);
    }
    // Give an empty suffix an extra chance so the sequence often ends in a digit.
    let suffix = if rng.random() {
      String::new()
    } else {
      TestUtil::random_simple_string(&mut rng)
    };
    expected.push_str(&suffix);
    actual.push_str(&suffix);
    check_one_term(&mut rng, &fixture.keyword, &actual, &expected)?;
  }
  fixture.tear_down()
}

// Visit every decimal digit with varying text on either side.
#[test]
fn test_random() -> Result<()> {
  let fixture = TestDecimalDigitFilter::set_up();
  let mut rng = random();
  let mut num_code_points_checked = 0;
  let mut codepoint = DECIMAL_DIGIT_CODEPOINTS.next_set_bit(0);
  while codepoint != NO_MORE_DOCS as usize {
    let ch = char::from_u32(codepoint as u32).unwrap();
    assert!(Character::is_digit(ch));
    // Add some a-z before and after the string.
    let prefix = TestUtil::random_simple_string(&mut rng);
    let suffix = TestUtil::random_simple_string(&mut rng);
    let mut expected = prefix.clone();
    let value = Character::get_numeric_value(ch);
    assert!(value <= 9);
    expected.push(char::from(b'0' + value));
    expected.push_str(&suffix);
    let mut actual = prefix;
    actual.push(ch);
    actual.push_str(&suffix);
    check_one_term(&mut rng, &fixture.keyword, &actual, &expected)?;
    num_code_points_checked += 1;
    codepoint = DECIMAL_DIGIT_CODEPOINTS.next_set_bit(codepoint + 1);
  }
  // Verify that the walk visited every digit in the set.
  assert_eq!(
    DECIMAL_DIGIT_CODEPOINTS.cardinality(),
    num_code_points_checked
  );
  fixture.tear_down()
}

// An empty term must pass through unchanged.
#[test]
fn test_empty_term() -> Result<()> {
  let fixture = TestDecimalDigitFilter::set_up();
  check_one_term(&mut random(), &fixture.keyword, "", "")?;
  fixture.tear_down()
}

// Exercise the digit filter with random input.
#[test]
fn test_random_strings() -> Result<()> {
  let fixture = TestDecimalDigitFilter::set_up();
  check_random_data(
    &mut random(),
    &fixture.tokenized,
    200 * random_multiplier(),
    20,
  )?;
  fixture.tear_down()
}

// Choose a random code point and return a nearby Unicode decimal digit.
fn get_random_decimal_digit<R: RngExt>(rng: &mut R) -> Result<char> {
  let approx = TestUtil::next_int(rng, 0, DECIMAL_DIGIT_CODEPOINTS.length() as i32 - 1) as usize;
  let digit = |point: usize| {
    let ch = char::from_u32(point as u32).unwrap();
    assert!(Character::is_digit(ch));
    ch
  };
  if DECIMAL_DIGIT_CODEPOINTS.get(approx)? {
    // The sampled code point is already a digit.
    return Ok(digit(approx));
  }
  // Seek up and down for the closest set bit.
  let lower = DECIMAL_DIGIT_CODEPOINTS.prev_set_bit(approx);
  let higher = DECIMAL_DIGIT_CODEPOINTS.next_set_bit(approx);
  // At either end of the set only one neighbor may exist.
  let Some(lower) = lower else {
    assert_ne!(higher, NO_MORE_DOCS as usize);
    return Ok(digit(higher));
  };
  if higher == NO_MORE_DOCS as usize {
    return Ok(digit(lower));
  }
  // Choose the closer digit when both neighbors exist.
  let cmp = (approx - lower).cmp(&(higher - approx));
  if cmp.is_eq() {
    // Dead even, flip a coin.
    return Ok(digit(if rng.random() { lower } else { higher }));
  }
  Ok(digit(if cmp.is_lt() { lower } else { higher }))
}

struct DigitAnalyzer<const KEYWORD: bool> {
  stored_value: AnalyzerStoredValue,
}
impl<const KEYWORD: bool> Analyzer for DigitAnalyzer<KEYWORD> {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let filter: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = if KEYWORD {
      let tokenizer = KeywordTokenizer::new()?;
      Box::new(DecimalDigitFilter::new(tokenizer))
    } else {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      Box::new(DecimalDigitFilter::new(tokenizer))
    };
    Ok(TokenStreamComponents::new(filter, None))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
impl<const KEYWORD: bool> Closeable for DigitAnalyzer<KEYWORD> {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
