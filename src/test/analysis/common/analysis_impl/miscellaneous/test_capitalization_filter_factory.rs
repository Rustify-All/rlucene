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
use crate::analysis::common::analysis_impl::miscellaneous::capitalization_filter_factory::CapitalizationFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestCapitalizationFilterFactory;

#[test]
fn test_capitalization() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("kiTTEN".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &["keep", "and the it BIG", "onlyFirstWord", "true"],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["Kitten"])
}

#[test]
fn test_capitalization2() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("and".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["And"])
}

// The mixed-case input misses the case-sensitive keep set, so normal capitalization applies.
#[test]
fn test_capitalization3() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("AnD".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["And"])
}

#[test]
fn test_capitalization4() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("AnD".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "false",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["And"])
}

#[test]
fn test_capitalization5() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("big".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["Big"])
}

#[test]
fn test_capitalization6() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("BIG".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["BIG"])
}

#[test]
fn test_capitalization7() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader("Hello thEre my Name is Ryan".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["Hello there my name is ryan"])
}

#[test]
fn test_capitalization8() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("Hello thEre my Name is Ryan".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "false",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["Hello", "There", "My", "Name", "Is", "Ryan"])
}

#[test]
fn test_capitalization9() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("Hello thEre my Name is Ryan".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "false",
      "minWordLength",
      "3",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["Hello", "There", "my", "Name", "is", "Ryan"])
}

#[test]
fn test_capitalization10() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("McKinley".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "false",
      "minWordLength",
      "3",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["Mckinley"])
}

// The configured "McK" prefix preserves the internal capital in "McKinley".
#[test]
fn test_capitalization11() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("McKinley".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "false",
      "minWordLength",
      "3",
      "okPrefix",
      "McK",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["McKinley"])
}

// A digit in the first position leaves the following letters lowercase.
#[test]
fn test_capitalization12() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("1st 2nd third".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "false",
      "minWordLength",
      "3",
      "okPrefix",
      "McK",
      "forceFirstLetter",
      "false",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["1st", "2nd", "Third"])
}

// Only the first occurrence of the kept word "the" gets a forced capital.
#[test]
fn test_capitalization13() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader("the The the".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "and the it BIG",
      "onlyFirstWord",
      "false",
      "minWordLength",
      "3",
      "okPrefix",
      "McK",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["The The the"])
}

// Case-insensitive lookup protects the spelling after the forced initial capital.
#[test]
fn test_keep_ignore_case() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader("kiTTEN".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "kitten",
      "keepIgnoreCase",
      "true",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "true",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["KiTTEN"])
}

// Disabling the forced capital preserves the entire matched spelling.
#[test]
fn test_keep_ignore_case2() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader("kiTTEN".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keep",
      "kitten",
      "keepIgnoreCase",
      "true",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "false",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["kiTTEN"])
}

// Without a keep list, keepIgnoreCase has no effect.
#[test]
fn test_keep_ignore_case3() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader("kiTTEN".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &[
      "keepIgnoreCase",
      "true",
      "onlyFirstWord",
      "true",
      "forceFirstLetter",
      "false",
    ],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["Kitten"])
}

// Each token has its own first word. The length threshold still excludes "helo".
#[test]
fn test_min_word_length() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("helo testing".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &["onlyFirstWord", "true", "minWordLength", "5"],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["helo", "Testing"])
}

// The word count starts over for each of the four one-word tokens.
#[test]
fn test_max_word_count() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("one two three four".into())?;
  let mut stream = token_filter_factory(CapitalizationFilterFactory::new, &["maxWordCount", "2"])?
    .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["One", "Two", "Three", "Four"])
}

// The keyword tokenizer puts four words in one token. Exceeding the limit restores the whole
// token.
#[test]
fn test_max_word_count2() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader("one two three four".into())?;
  let mut stream = token_filter_factory(CapitalizationFilterFactory::new, &["maxWordCount", "2"])?
    .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["one two three four"])
}

// The length limit is exclusive. At a limit of two, "is" stays lowercase and "a" becomes "A".
#[test]
fn test_max_token_length() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("this is a test".into())?;
  let mut stream =
    token_filter_factory(CapitalizationFilterFactory::new, &["maxTokenLength", "2"])?
      .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["this", "is", "A", "test"])
}

// A kept word at the start of the token can still have its first letter capitalized.
#[test]
fn test_force_first_letter_with_keep() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("kitten".into())?;
  let mut stream = token_filter_factory(
    CapitalizationFilterFactory::new,
    &["keep", "kitten", "forceFirstLetter", "true"],
  )?
  .create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["Kitten"])
}
#[test]
fn test_bogus_arguments() -> Result<()> {
  let error = token_filter_factory(
    CapitalizationFilterFactory::new,
    &["bogusArg", "bogusValue"],
  )
  .err()
  .expect("invalid arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(error.to_string().contains("Unknown parameters"), "{error}");
  Ok(())
}
// Check that each negative limit produces an invalid-argument error.
#[test]
fn test_invalid_arguments() -> Result<()> {
  for arg in ["minWordLength", "maxTokenLength", "maxWordCount"] {
    let mut tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    tokenizer.set_reader("foo foobar super-duper-trooper".into())?;
    let error = token_filter_factory(
      CapitalizationFilterFactory::new,
      &[
        "keep",
        "and the it BIG",
        "onlyFirstWord",
        "false",
        arg,
        "-3",
        "okPrefix",
        "McK",
        "forceFirstLetter",
        "true",
      ],
    )
    .map(|factory| factory.create(tokenizer))
    .err()
    .expect("invalid argument");
    assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
    let message = error.to_string();
    assert!(
      message.contains(&format!("{arg} must be greater than or equal to zero"))
        || message.contains(&format!("{arg} must be greater than zero"))
    );
  }
  Ok(())
}
