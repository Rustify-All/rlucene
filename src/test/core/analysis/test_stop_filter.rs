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
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents4, assert_token_stream_contents12,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{random, random_from_seed};
use rand::prelude::SliceRandom;
use rand::{Rng, RngExt};
use std::collections::HashSet;
use std::sync::Arc;

const MAX_NUMBER_OF_TOKENS: usize = 50;

#[allow(dead_code)] // for quick search
struct TestStopFilter;

// Lucene's TestStopAnalyzer covers other StopFilter behavior.
#[test]
fn test_exact_case() -> Result<()> {
  let mut random = random();
  let mut stop_words = CharArraySet::new(false);
  stop_words.add_all(["is", "the", "Time"]);
  let mut input = MockTokenizer::with_default_max_token_length(
    random_from_seed(random.random()),
    WHITESPACE.clone(),
    false,
  );
  input.set_reader("Now is The Time".into())?;
  let mut stream = StopFilter::new(input, Arc::new(stop_words));
  assert_token_stream_contents12(&mut stream, &["Now", "The"])
}

#[test]
fn test_stop_filter() -> Result<()> {
  let mut random = random();
  let stop_set = StopFilter::make_stop_set(["is", "the", "Time"]);
  let mut input = MockTokenizer::with_default_max_token_length(
    random_from_seed(random.random()),
    WHITESPACE.clone(),
    false,
  );
  input.set_reader("Now is The Time".into())?;
  let mut stream = StopFilter::new(input, stop_set);
  assert_token_stream_contents12(&mut stream, &["Now", "The"])
}

/// Checks the surviving terms in source order. The helper uses the original
/// positions to skip stop words when constructing the expected sequence.
/// It does not inspect the emitted position increments.
#[test]
fn test_token_position_with_stopword_filter() -> Result<()> {
  let mut random = random();
  // at least 1 token
  let number_of_tokens = random.random_range(1..MAX_NUMBER_OF_TOKENS);
  let mut text = String::new();
  let mut stop_words = Vec::with_capacity(number_of_tokens);
  let mut stopword_positions = Vec::with_capacity(number_of_tokens);
  generate_test_set_with_stopwords_and_stopword_positions(
    &mut random,
    number_of_tokens,
    &mut text,
    &mut stop_words,
    &mut stopword_positions,
  );

  let stop_set = StopFilter::make_stop_set(&stop_words);
  let mut input = MockTokenizer::with_default_max_token_length(
    random_from_seed(random.random()),
    WHITESPACE.clone(),
    false,
  );
  input.set_reader(text.into())?;
  // Compare the emitted terms with the expected non-stop words.
  let mut stop_filter = StopFilter::new(input, stop_set);
  do_test_stopwords_positions(&mut stop_filter, &stopword_positions, number_of_tokens)
}

/// Checks that chaining two filters removes the union of their stop words
/// and preserves the order of the remaining terms.
#[test]
fn test_token_positions_with_concatenated_stopword_filters() -> Result<()> {
  let mut random = random();
  // at least 1 token
  let number_of_tokens = random.random_range(1..MAX_NUMBER_OF_TOKENS);
  let mut text = String::new();
  let mut stop_words = Vec::with_capacity(number_of_tokens);
  let mut stopword_positions = Vec::new();
  generate_test_set_with_stopwords_and_stopword_positions(
    &mut random,
    number_of_tokens,
    &mut text,
    &mut stop_words,
    &mut stopword_positions,
  );

  // Split the shuffled stop words into two disjoint sets. The first can be empty.
  // For example, filtering [a, c, e] and then [b, d] should remove the same words
  // as filtering [a, b, c, d, e] in one pass.
  let partition = random.random_range(0..stop_words.len());
  stop_words.shuffle(&mut random);
  let stop_words_random_partition = &stop_words[..partition];
  let mut stop_words_remaining: HashSet<&String> = stop_words.iter().collect();
  // Remove the first partition from the full set of stop words.
  for stop_word in stop_words_random_partition {
    stop_words_remaining.remove(stop_word);
  }

  let first_stop_set = StopFilter::make_stop_set(stop_words_random_partition);
  let second_stop_set = StopFilter::make_stop_set_with_ignore_case(&stop_words_remaining, false);
  let mut input = MockTokenizer::with_default_max_token_length(
    random_from_seed(random.random()),
    WHITESPACE.clone(),
    false,
  );
  input.set_reader(text.into())?;

  // Chain two `StopFilter`s, one for each stopword partition.
  // The first filter handles the first partition.
  let stop_filter = StopFilter::new(input, first_stop_set);
  let mut concatenated_stop_filter = StopFilter::new(stop_filter, second_stop_set);

  // The expected sequence skips the original positions of both sets of stop words.
  do_test_stopwords_positions(
    &mut concatenated_stop_filter,
    &stopword_positions,
    number_of_tokens,
  )
}

// LUCENE-3849. Removing the trailing "of" leaves a position increment of
// one at `end()`. The final offset still includes the entire input.
#[test]
fn test_end_stopword() -> Result<()> {
  let mut random = random();
  let stop_set = StopFilter::make_stop_set(["of"]);
  let mut input = MockTokenizer::with_default_max_token_length(
    random_from_seed(random.random()),
    WHITESPACE.clone(),
    false,
  );
  input.set_reader("test of".into())?;
  let mut stop_filter = StopFilter::new(input, stop_set);
  assert_token_stream_contents4(
    &mut stop_filter,
    &["test"],
    Some(&[0]),
    Some(&[4]),
    None,
    Some(&[1]),
    None,
    Some(7),
    Some(1),
    None,
    true,
    None,
  )
}

/// Appends the English names of the numbers in `0..number_of_tokens` to
/// `text`, each followed by a space. Records the selected stop words in
/// `stop_words` and their zero-based source positions in `stopword_positions`.
fn generate_test_set_with_stopwords_and_stopword_positions<R>(
  random: &mut R,
  number_of_tokens: usize,
  text: &mut String,
  stop_words: &mut Vec<String>,
  stopword_positions: &mut Vec<usize>,
) where
  R: Rng + ?Sized,
{
  for i in 0..number_of_tokens {
    let mut token = English::int_to_english(i as i32);
    token.truncate(token.trim().len());
    text.push_str(&token);
    text.push(' ');
    if i == 0 || random.random_bool(0.5) {
      // Always include the first token so the stop list is nonempty. Include each later token with
      // probability one half.
      stop_words.push(token);
      stopword_positions.push(i);
    }
  }
}

fn do_test_stopwords_positions<T>(
  stop_filter: &mut T,
  stopword_positions: &[usize],
  number_of_tokens: usize,
) -> Result<()>
where
  T: TokenStream,
  T::Attrs: std::fmt::Display,
{
  // Lucene also logs the positions and token text here when VERBOSE is enabled.
  stop_filter.reset()?;
  for i in 0..number_of_tokens {
    if stopword_positions.contains(&i) {
      // A position in `stopword_positions` is skipped because it contains a stopword.
      continue;
    }
    assert!(stop_filter.increment_token()?);
    let token = English::int_to_english(i as i32);
    assert_eq!(token.trim(), stop_filter.get_attribute_source().to_string());
  }
  assert!(!stop_filter.increment_token()?);
  stop_filter.end()?;
  stop_filter.close()
}
