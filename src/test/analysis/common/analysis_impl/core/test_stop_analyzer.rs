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
use crate::analysis::common::analysis_impl::core::stop_analyzer::StopAnalyzer;
use crate::analysis::common::analysis_impl::en::english_analyzer::ENGLISH_STOP_WORDS_SET;
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashSet;
use std::sync::Arc;

struct TestStopAnalyzer {
  stop: StopAnalyzer,
  invalid_tokens: HashSet<String>,
}

impl TestStopAnalyzer {
  fn set_up() -> Self {
    let invalid_tokens = ENGLISH_STOP_WORDS_SET
      .iter()
      .map(|word| word.iter().collect())
      .collect();
    let stop = StopAnalyzer::new(ENGLISH_STOP_WORDS_SET.clone());
    Self {
      stop,
      invalid_tokens,
    }
  }
  fn tear_down(mut self) -> Result<()> {
    self.stop.close()
  }
}

#[test]
fn test_defaults() -> Result<()> {
  let fixture = TestStopAnalyzer::set_up();
  {
    let mut stream = fixture
      .stop
      .token_stream_from_text("test", "This is a test of the english stop analyzer".into())?;
    stream.reset()?;
    while stream.increment_token()? {
      assert!(
        !fixture
          .invalid_tokens
          .contains(&stream.get_attribute_source().to_string())
      );
    }
    stream.end()?;
    stream.close()?;
  }
  fixture.tear_down()
}

#[test]
fn test_stop_list() -> Result<()> {
  let fixture = TestStopAnalyzer::set_up();
  let mut stop_words_set = CharArraySet::new(false);
  stop_words_set.add_all(["good", "test", "analyzer"]);
  let stop_words_set = Arc::new(stop_words_set);
  let mut new_stop = StopAnalyzer::new(stop_words_set.clone());
  {
    let mut stream = new_stop.token_stream_from_text(
      "test",
      "This is a good test of the english stop analyzer".into(),
    )?;
    stream.reset()?;
    while stream.increment_token()? {
      let text = stream.get_attribute_source().to_string();
      assert!(!stop_words_set.contains_key_str(&text));
    }
    stream.end()?;
    stream.close()?;
  }
  new_stop.close()?;
  fixture.tear_down()
}

#[test]
fn test_stop_list_positions() -> Result<()> {
  let fixture = TestStopAnalyzer::set_up();
  let mut stop_words_set = CharArraySet::new(false);
  stop_words_set.add_all(["good", "test", "analyzer"]);
  let stop_words_set = Arc::new(stop_words_set);
  let mut new_stop = StopAnalyzer::new(stop_words_set.clone());
  let s = "This is a good test of the english stop analyzer with positions";
  let expected_incr = [1, 1, 1, 3, 1, 1, 1, 2, 1];
  {
    let mut stream = new_stop.token_stream_from_text("test", s.into())?;
    let mut i = 0;
    stream
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
    stream.reset()?;
    while stream.increment_token()? {
      let text = stream.get_attribute_source().to_string();
      assert!(!stop_words_set.contains_key_str(&text));
      assert_eq!(
        expected_incr[i],
        stream.get_attribute_source().get_position_increment()?
      );
      i += 1;
    }
    stream.end()?;
    stream.close()?;
  }
  new_stop.close()?;
  fixture.tear_down()
}
