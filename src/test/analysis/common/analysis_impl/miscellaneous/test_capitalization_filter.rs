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
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::analysis::common::analysis_impl::miscellaneous::capitalization_filter::CapitalizationFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::lucene_test_case::random_multiplier;
use std::sync::Arc;

use crate::analysis::common::analysis_impl::miscellaneous::capitalization_filter::CapitalizationOptions;
use crate::core::analysis::char_array_set::CharArraySet;

#[allow(dead_code)] // for quick search
struct TestCapitalizationFilter;

#[test]
fn test_capitalization() -> Result<()> {
  let mut keep = CharArraySet::new(false);
  keep.add_all(["and", "the", "it", "BIG"]);
  let keep = Arc::new(keep);
  assert_capitalizes_to(
    "kiTTEN",
    &["Kitten"],
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  assert_capitalizes_to(
    "and",
    &["And"],
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  assert_capitalizes_to(
    "AnD",
    &["And"],
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  // The keep set is case-sensitive. "AnD" still gets normal capitalization with
  // force_first_letter disabled.
  assert_capitalizes_to(
    "AnD",
    &["And"],
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: false,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  assert_capitalizes_to(
    "big",
    &["Big"],
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  assert_capitalizes_to(
    "BIG",
    &["BIG"],
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  // The keyword tokenizer passes the whole phrase as one token. Only its first word is
  // capitalized.
  assert_capitalizes_to_keyword(
    "Hello thEre my Name is Ryan",
    "Hello there my name is ryan",
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  // Whitespace tokenization gives each word its own token.
  assert_capitalizes_to(
    "Hello thEre my Name is Ryan",
    &["Hello", "There", "My", "Name", "Is", "Ryan"],
    CapitalizationOptions {
      only_first_word: false,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  // The minimum length of three leaves "my" and "is" untouched.
  assert_capitalizes_to(
    "Hello thEre my Name is Ryan",
    &["Hello", "There", "my", "Name", "is", "Ryan"],
    CapitalizationOptions {
      only_first_word: false,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 3,
      ..Default::default()
    },
  )?;

  // By default, lowercasing the tail also changes the internal capital in "McKinley".
  assert_capitalizes_to(
    "McKinley",
    &["Mckinley"],
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  // A matching "McK" prefix protects the spelling of the entire word.
  assert_capitalizes_to(
    "McKinley",
    &["McKinley"],
    CapitalizationOptions {
      only_first_word: true,
      keep: Some(keep.clone()),
      force_first_letter: true,
      ok_prefix: Arc::from(["McK".chars().collect()]),
      min_word_length: 0,
      ..Default::default()
    },
  )?;

  // A leading digit stays in place. Capitalization applies to the first character only.
  assert_capitalizes_to(
    "1st 2nd third",
    &["1st", "2nd", "Third"],
    CapitalizationOptions {
      only_first_word: false,
      keep: Some(keep.clone()),
      force_first_letter: false,

      min_word_length: 0,
      ..Default::default()
    },
  )?;

  // Force the initial letter of the first kept word while leaving the final "the" lowercase.
  assert_capitalizes_to_keyword(
    "the The the",
    "The The the",
    CapitalizationOptions {
      only_first_word: false,
      keep: Some(keep.clone()),
      force_first_letter: true,

      min_word_length: 0,
      ..Default::default()
    },
  )?;
  Ok(())
}

fn assert_capitalizes_to_tokenizer<T: TokenStream<Attrs = Attributes>>(
  tokenizer: T,
  expected: &[&str],
  options: CapitalizationOptions,
) -> Result<()> {
  let mut filter = CapitalizationFilter::with_options(tokenizer, options)?;
  assert_token_stream_contents12(&mut filter, expected)
}
fn assert_capitalizes_to(
  input: &str,
  expected: &[&str],
  options: CapitalizationOptions,
) -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(input.into())?;
  assert_capitalizes_to_tokenizer(tokenizer, expected, options)
}
fn assert_capitalizes_to_keyword(
  input: &str,
  expected: &str,
  options: CapitalizationOptions,
) -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader(input.into())?;
  assert_capitalizes_to_tokenizer(tokenizer, &[expected], options)
}
// Check token stream invariants when the capitalization filter sees random text.
#[test]
fn test_random_string() -> Result<()> {
  struct CapitalizationAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for CapitalizationAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      let filter = CapitalizationFilter::new(tokenizer);
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for CapitalizationAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  let a = Arc::new(CapitalizationAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  });
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}

#[test]
fn test_empty_term() -> Result<()> {
  struct EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for EmptyTermAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = KeywordTokenizer::new()?;
      let filter = CapitalizationFilter::new(tokenizer);
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for EmptyTermAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  let mut a = EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()
}
// Check each constructor limit separately so a failure identifies the invalid setting.
#[test]
fn test_illegal_arguments() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("accept only valid arguments".into())?;
  let e = CapitalizationFilter::with_options(
    tokenizer,
    CapitalizationOptions {
      min_word_length: -1,
      ..Default::default()
    },
  )
  .err()
  .expect("invalid limit");
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

#[test]
fn test_illegal_arguments1() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("accept only valid arguments".into())?;
  let e = CapitalizationFilter::with_options(
    tokenizer,
    CapitalizationOptions {
      max_word_count: -10,
      ..Default::default()
    },
  )
  .err()
  .expect("invalid limit");
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

#[test]
fn test_illegal_arguments2() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("accept only valid arguments".into())?;
  let e = CapitalizationFilter::with_options(
    tokenizer,
    CapitalizationOptions {
      max_token_length: -50,
      ..Default::default()
    },
  )
  .err()
  .expect("invalid limit");
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
