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
use crate::analysis::common::analysis_impl::miscellaneous::limit_token_position_filter::LimitTokenPositionFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents14;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents16;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::analysis::{canned_token_stream::CannedTokenStream, token};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestLimitTokenPositionFilter;

#[test]
fn test_max_position2() -> Result<()> {
  struct PositionAnalyzer {
    stored_value: AnalyzerStoredValue,
    consume_all: bool,
  }

  impl Analyzer for PositionAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let mut tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      tokenizer.set_enable_checks(self.consume_all);
      let filter =
        LimitTokenPositionFilter::with_consume_all_tokens(tokenizer, 2, self.consume_all)?;
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for PositionAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  for consume_all in [true, false] {
    let mut a = PositionAnalyzer {
      stored_value: AnalyzerStoredValue::new(),
      consume_all,
    };
    // Only a fully consumed stream is guaranteed to end at the input length.
    assert_token_stream_contents16(
      &mut *a.token_stream_from_text("dummy", "1  2     3  4  5".into())?,
      &["1", "2"],
      Some(&[0, 3]),
      Some(&[1, 4]),
      consume_all.then_some(16),
    )?;
    assert_token_stream_contents16(
      &mut *a.token_stream("dummy", StringReader::new("1 2 3 4 5").into())?,
      &["1", "2"],
      Some(&[0, 2]),
      Some(&[1, 3]),
      consume_all.then_some(9),
    )?;
    assert_token_stream_contents16(
      &mut *a.token_stream_from_text("dummy", "1  ".into())?,
      &["1"],
      Some(&[0]),
      Some(&[1]),
      consume_all.then_some(3),
    )?;
    assert_token_stream_contents16(
      &mut *a.token_stream_from_text("dummy", "1  2  ".into())?,
      &["1", "2"],
      Some(&[0, 3]),
      Some(&[1, 4]),
      consume_all.then_some(6),
    )?;
    a.close()?;
  }
  Ok(())
}

#[test]
fn test_max_position3_with_synomyms() -> Result<()> {
  for consume_all in [true, false] {
    // SynonymFilter output for "one two three four five". "only" is at position 4.
    let stream = CannedTokenStream::with_offset_pos_inc(
      23,
      0,
      vec![
        token::with_pos_inc("one", 1, 0, 3)?,
        token::with_pos_inc("first", 0, 0, 3)?,
        token::with_pos_inc("alpha", 0, 0, 3)?,
        token::with_pos_inc("beguine", 0, 0, 3)?,
        token::with_pos_inc("and", 0, 0, 3)?,
        token::with_pos_inc("two", 1, 4, 7)?,
        token::with_pos_inc("indubitably", 0, 4, 7)?,
        token::with_pos_inc("dopple", 0, 4, 7)?,
        token::with_pos_inc("three", 1, 8, 13)?,
        token::with_pos_inc("single", 0, 8, 13)?,
        token::with_pos_inc("ganger", 0, 8, 13)?,
        token::with_pos_inc("four", 1, 14, 18)?,
        token::with_pos_inc("only", 0, 14, 18)?,
        token::with_pos_inc("five", 1, 19, 23)?,
      ],
    );
    let mut stream = LimitTokenPositionFilter::with_consume_all_tokens(stream, 3, consume_all)?;
    assert_token_stream_contents14(
      &mut stream,
      &[
        "one",
        "first",
        "alpha",
        "beguine",
        "and",
        "two",
        "indubitably",
        "dopple",
        "three",
        "single",
        "ganger",
      ],
      Some(&[1, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0]),
    )?;
  }
  Ok(())
}

#[test]
fn test_illegal_arguments() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("one two three four five".into())?;
  let error = LimitTokenPositionFilter::new(tokenizer, 0)
    .err()
    .expect("illegal arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
