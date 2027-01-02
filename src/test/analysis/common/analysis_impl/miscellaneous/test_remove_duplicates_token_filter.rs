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
use crate::analysis::common::analysis_impl::miscellaneous::remove_duplicates_token_filter::RemoveDuplicatesTokenFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE};
use crate::test_framework::core::util::lucene_test_case::at_least;
use crate::test_framework::core::util::lucene_test_case::random;
use std::sync::{Arc, LazyLock};

use crate::analysis::common::analysis_impl::synonym::{
  synonym_graph_filter::SynonymGraphFilter,
  synonym_map::{Builder, SynonymMap},
};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::{Token, with_range};
use crate::test_framework::core::util::test_util::TestUtil;
use fancy_regex::Regex;
use rand::{Rng, RngExt};

#[allow(dead_code)] // for quick search
struct TestRemoveDuplicatesTokenFilter;

fn tok_with_offsets(pos: i32, t: &str, start: i32, end: i32) -> Result<Token> {
  let mut tok = with_range(Some(t), start, end)?;
  tok.set_position_increment(pos)?;
  Ok(tok)
}

fn tok(pos: i32, t: &str) -> Result<Token> {
  tok_with_offsets(pos, t, 0, 0)
}

fn test_dups(expected: &str, tokens: Vec<Token>) -> Result<()> {
  let stream = CannedTokenStream::new(tokens);
  let mut stream = RemoveDuplicatesTokenFilter::new(stream);
  // Java split("\\s") keeps internal empty terms and drops trailing ones.
  let mut terms: Vec<_> = expected
    .split([' ', '\t', '\n', '\u{b}', '\u{c}', '\r'])
    .collect();
  if !expected.is_empty() {
    while terms.last() == Some(&"") {
      terms.pop();
    }
  }
  assert_token_stream_contents12(&mut stream, &terms)
}
#[test]
fn test_no_dups() -> Result<()> {
  test_dups(
    "A B B C D E",
    vec![
      tok_with_offsets(1, "A", 0, 4)?,
      tok_with_offsets(1, "B", 5, 10)?,
      tok_with_offsets(1, "B", 11, 15)?,
      tok_with_offsets(1, "C", 16, 20)?,
      tok_with_offsets(0, "D", 16, 20)?,
      tok_with_offsets(1, "E", 21, 25)?,
    ],
  )
}

// Two copies of "B" at the same position collapse even with different offsets. "C" and "D" remain
// distinct despite sharing both position and offsets.
#[test]
fn test_simple_dups() -> Result<()> {
  test_dups(
    "A B C D E",
    vec![
      tok_with_offsets(1, "A", 0, 4)?,
      tok_with_offsets(1, "B", 5, 10)?,
      tok_with_offsets(0, "B", 11, 15)?,
      tok_with_offsets(1, "C", 16, 20)?,
      tok_with_offsets(0, "D", 16, 20)?,
      tok_with_offsets(1, "E", 21, 25)?,
    ],
  )
}

// A later "J" at the same position is still a duplicate when "K" intervenes.
#[test]
fn test_complex_dups() -> Result<()> {
  test_dups(
    "A B C D E F G H I J K",
    vec![
      tok(1, "A")?,
      tok(1, "B")?,
      tok(0, "B")?,
      tok(1, "C")?,
      tok(1, "D")?,
      tok(0, "D")?,
      tok(0, "D")?,
      tok(1, "E")?,
      tok(1, "F")?,
      tok(0, "F")?,
      tok(1, "G")?,
      tok(0, "H")?,
      tok(0, "H")?,
      tok(1, "I")?,
      tok(1, "J")?,
      tok(0, "K")?,
      tok(0, "J")?,
    ],
  )
}
// Reject empty strings and embedded NUL characters because NUL separates terms in the map.
fn random_non_empty_string<R: Rng + ?Sized>(rng: &mut R) -> String {
  loop {
    let s = TestUtil::random_unicode_string(rng);
    let s = s.trim_matches(|c| c <= ' ');
    if !s.is_empty() && !s.contains('\0') {
      return s.to_owned();
    }
  }
}

// Convert each run of spaces into one internal word separator on both sides of the rule.
fn add(b: &mut Builder, input: &str, output: &str, keep_orig: bool) -> Result<()> {
  static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(" +").expect("space pattern"));
  b.add(
    &SPACES.replace_all(input, "\0"),
    &SPACES.replace_all(output, "\0"),
    keep_orig,
  )
}

// Generate synonyms with optional rule deduplication and case folding, then check the stream
// after removing duplicates at each position.
#[test]
fn test_random_strings() -> Result<()> {
  struct RemoveDuplicatesTokenAnalyzer {
    map: Arc<SynonymMap>,
    ignore_case: bool,
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for RemoveDuplicatesTokenAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
      let stream = SynonymGraphFilter::new(tokenizer, self.map.clone(), self.ignore_case)?;
      let filter = RemoveDuplicatesTokenFilter::new(stream);
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for RemoveDuplicatesTokenAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  let mut rng = random();
  let num_iters = at_least(&mut rng, 3);
  for _ in 0..num_iters {
    let mut b = Builder::with_dedup(rng.random())?;
    let num_entries = at_least(&mut rng, 10);
    for _ in 0..num_entries {
      add(
        &mut b,
        &random_non_empty_string(&mut rng),
        &random_non_empty_string(&mut rng),
        rng.random(),
      )?;
    }
    let map = Arc::new(b.build()?);
    let ignore_case = rng.random();
    let a = Arc::new(RemoveDuplicatesTokenAnalyzer {
      map,
      ignore_case,
      stored_value: AnalyzerStoredValue::new(),
    });
    check_random_data(&mut rng, &a, 200, 20)?;
    Arc::into_inner(a).expect("released analyzer").close()?;
  }
  Ok(())
}

#[test]
fn test_empty_term() -> Result<()> {
  struct EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for EmptyTermAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = KeywordTokenizer::new()?;
      let filter = RemoveDuplicatesTokenFilter::new(tokenizer);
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
