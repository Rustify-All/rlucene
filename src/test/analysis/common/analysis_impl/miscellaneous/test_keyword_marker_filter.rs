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
use crate::analysis::common::analysis_impl::miscellaneous::pattern_keyword_marker_filter::PatternKeywordMarkerFilter;
use crate::analysis::common::analysis_impl::miscellaneous::set_keyword_marker_filter::SetKeywordMarkerFilter;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestKeywordMarkerFilter;

#[test]
fn test_set_filter_increment_token() -> Result<()> {
  let mut set = CharArraySet::new(true);
  set.add_str("lucenefox");
  let set = Arc::new(set);
  let output = ["the", "quick", "brown", "LuceneFox", "jumps"];
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("The quIck browN LuceneFox Jumps".into())?;
  let mut ts = LowerCaseFilterMock::new(SetKeywordMarkerFilter::new(tokenizer, Arc::clone(&set)));
  assert_token_stream_contents12(&mut ts, &output)?;
  let mut mixed_case_set = CharArraySet::new(false);
  mixed_case_set.add_str("LuceneFox");
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("The quIck browN LuceneFox Jumps".into())?;
  let mut ts = LowerCaseFilterMock::new(SetKeywordMarkerFilter::new(tokenizer, mixed_case_set));
  assert_token_stream_contents12(&mut ts, &output)?;
  let set2 = set;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("The quIck browN LuceneFox Jumps".into())?;
  let mut ts = LowerCaseFilterMock::new(SetKeywordMarkerFilter::new(tokenizer, set2));
  assert_token_stream_contents12(&mut ts, &output)
}

#[test]
fn test_pattern_filter_increment_token() -> Result<()> {
  let output = ["the", "quick", "brown", "LuceneFox", "jumps"];
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("The quIck browN LuceneFox Jumps".into())?;
  let mut ts = LowerCaseFilterMock::new(PatternKeywordMarkerFilter::new(
    tokenizer,
    "[a-zA-Z]+[fF]ox",
  )?);
  assert_token_stream_contents12(&mut ts, &output)?;
  let output = ["the", "quick", "brown", "lucenefox", "jumps"];
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("The quIck browN LuceneFox Jumps".into())?;
  let mut ts = LowerCaseFilterMock::new(PatternKeywordMarkerFilter::new(
    tokenizer,
    "[a-zA-Z]+[f]ox",
  )?);
  assert_token_stream_contents12(&mut ts, &output)
}

// LUCENE-2901. Each marker must preserve keywords set by earlier markers. The downstream
// lowercase filter should leave the union of their matches untouched.
#[test]
fn test_composition() -> Result<()> {
  let output = ["Dogs", "Trees", "Birds", "Houses"];
  let mut first = CharArraySet::new(false);
  first.add_all(["Birds", "Houses"]);
  let mut second = CharArraySet::new(false);
  second.add_all(["Dogs", "Trees"]);
  let second = Arc::new(second);
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("Dogs Trees Birds Houses".into())?;
  let mut ts = LowerCaseFilterMock::new(SetKeywordMarkerFilter::new(
    SetKeywordMarkerFilter::new(tokenizer, first),
    Arc::clone(&second),
  ));
  assert_token_stream_contents12(&mut ts, &output)?;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("Dogs Trees Birds Houses".into())?;
  let mut ts = LowerCaseFilterMock::new(PatternKeywordMarkerFilter::new(
    PatternKeywordMarkerFilter::new(tokenizer, "Birds|Houses")?,
    "Dogs|Trees",
  )?);
  assert_token_stream_contents12(&mut ts, &output)?;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("Dogs Trees Birds Houses".into())?;
  let mut ts = LowerCaseFilterMock::new(SetKeywordMarkerFilter::new(
    PatternKeywordMarkerFilter::new(tokenizer, "Birds|Houses")?,
    second,
  ));
  assert_token_stream_contents12(&mut ts, &output)
}

struct LowerCaseFilterMock<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream> LowerCaseFilterMock<T> {
  fn new(input: T) -> Self {
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}

impl<T: TokenStream> TokenStream for LowerCaseFilterMock<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.base.input.increment_token()? {
      let att = self.base.get_attribute_source_mut();
      if !att.is_keyword()? {
        let term = att.buffer()?[..att.length()?]
          .iter()
          .collect::<String>()
          .to_lowercase();
        att.set_empty()?.append_str(Some(&term))?;
      }
      return Ok(true);
    }
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream> TokenFilter for LowerCaseFilterMock<T> {}

impl<T: TokenStream> Closeable for LowerCaseFilterMock<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
