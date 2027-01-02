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
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer::WhitespaceTokenizer;
use crate::analysis::common::analysis_impl::en::porter_stem_filter::PorterStemFilter;
use crate::analysis::common::analysis_impl::miscellaneous::stemmer_override_filter::{
  Builder, StemmerOverrideFilter,
};
use crate::core::analysis::character_utils::CharacterUtils;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::util::char_tokenizer::CharTokenizerBase;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::util::lucene_test_case::{at_least, random};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::collections::{HashMap, HashSet};

#[allow(dead_code)] // for quick search
struct TestStemmerOverrideFilter;

fn keyword_tokenizer(data: &str) -> Result<KeywordTokenizer> {
  let mut tokenizer = KeywordTokenizer::new()?;
  tokenizer.set_reader(data.into())?;
  Ok(tokenizer)
}

// Porter must leave the override unchanged when the filter marks it as a keyword.
#[test]
fn test_override() -> Result<()> {
  let mut builder = Builder::new();
  assert!(builder.add("booked", "books"));
  let tokenizer = keyword_tokenizer("booked")?;
  let mut stream = PorterStemFilter::new(StemmerOverrideFilter::new(tokenizer, builder.build()?));
  assert_token_stream_contents12(&mut stream, &["books"])
}

// Case folding applies to the lookup key. The replacement keeps its spelling through Porter
// stemming.
#[test]
fn test_ignore_case() -> Result<()> {
  let mut builder = Builder::with_ignore_case(true);
  assert!(builder.add("boOkEd", "books"));
  let tokenizer = keyword_tokenizer("BooKeD")?;
  let mut stream = PorterStemFilter::new(StemmerOverrideFilter::new(tokenizer, builder.build()?));
  assert_token_stream_contents12(&mut stream, &["books"])
}

// An empty dictionary must allow the stream to run without a lookup.
#[test]
fn test_no_overrides() -> Result<()> {
  let builder = Builder::with_ignore_case(true);

  let tokenizer = keyword_tokenizer("book")?;
  let mut stream = PorterStemFilter::new(StemmerOverrideFilter::new(tokenizer, builder.build()?));
  assert_token_stream_contents12(&mut stream, &["book"])
}

#[test]
fn test_random_realistic_white_space() -> Result<()> {
  let mut map = HashMap::new();
  let mut rng = random();
  let num_terms = at_least(&mut rng, 50);
  let mut seen = HashSet::new();
  let ignore_case = rng.random::<bool>();
  for _ in 0..num_terms {
    let value = TestUtil::random_realistic_unicode_string(&mut rng);
    let input: String = value
      .chars()
      .filter(|ch| WhitespaceTokenizer.is_token_char(ch))
      .collect();
    if !input.is_empty() {
      // Deduplicate keys using the same character mapping as the builder so case variants cannot
      // supply conflicting expected outputs.
      let mut key: Vec<char> = input.chars().collect();
      if ignore_case {
        let len = key.len();
        CharacterUtils::convert_to_lower_case(&mut key, 0, len);
      }
      if seen.insert(key) {
        let output = TestUtil::random_simple_string(&mut rng);
        map.insert(
          input,
          if output.is_empty() {
            "a".to_owned()
          } else {
            output
          },
        );
      }
    }
  }
  // Keep at least one mapping even when every generated input was empty or whitespace.
  if map.is_empty() {
    map.insert("booked".to_owned(), "books".to_owned());
  }
  let mut builder = Builder::with_ignore_case(ignore_case);
  let mut input = String::new();
  let mut output = Vec::new();
  for (key, value) in &map {
    builder.add(key, value);
    if rng.random::<bool>() || output.is_empty() {
      input.push_str(key);
      input.push(' ');
      output.push(value.as_str());
    }
  }
  let mut tokenizer = WhitespaceTokenizer::new()?;
  tokenizer.set_reader(input.into())?;
  let mut stream = PorterStemFilter::new(StemmerOverrideFilter::new(tokenizer, builder.build()?));
  assert_token_stream_contents12(&mut stream, &output)
}

#[test]
fn test_random_realistic_keyword() -> Result<()> {
  let mut map = HashMap::new();
  let mut rng = random();
  let num_terms = at_least(&mut rng, 50);
  for _ in 0..num_terms {
    let input = TestUtil::random_realistic_unicode_string(&mut rng);
    if !input.is_empty() {
      let output = TestUtil::random_simple_string(&mut rng);
      map.insert(
        input,
        if output.is_empty() {
          "a".to_owned()
        } else {
          output
        },
      );
    }
  }
  if map.is_empty() {
    map.insert("booked".to_owned(), "books".to_owned());
  }
  // Case variants may map to different outputs here.
  let mut builder = Builder::with_ignore_case(false);
  for (key, value) in &map {
    builder.add(key, value);
  }
  let dictionary = builder.build()?;
  for (key, value) in map {
    if rng.random::<bool>() {
      let mut stream = PorterStemFilter::new(StemmerOverrideFilter::new(
        keyword_tokenizer(&key)?,
        dictionary.clone(),
      ));
      assert_token_stream_contents12(&mut stream, &[&value])?;
    }
  }
  Ok(())
}
