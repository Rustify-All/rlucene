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
use crate::analysis::common::analysis_impl::pattern::pattern_typing_filter_factory::PatternTypingFilterFactory;

use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents1;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::with_range;
use crate::test_framework::core::util::string_mock_resource_loader::StringMockResourceLoader;
#[allow(dead_code)] // for quick search
struct TestPatternTypingFilterFactory;

// Loading rules from the pattern file must preserve both their order and their flag values.
#[test]
fn test_factory() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("One"), 0, 2)?,
    with_range(Some("forty-two"), 11, 13)?,
    with_range(Some("4-2"), 15, 19)?,
  ]);
  let factory = token_filter_factory_with_loader(
    PatternTypingFilterFactory::new,
    &StringMockResourceLoader::new(
      "6 \\b(\\d+)-(\\d+) ::: $1_hnum_$2\n2 \\b(\\w+)-(\\w+) ::: $1_hword_$2",
    ),
    &["patternFile", "patterns.txt"],
  )?;
  let mut ts = factory.create(ts);
  assert_token_stream_contents1(
    &mut ts,
    &["One", "forty-two", "4-2"],
    None,
    None,
    Some(&["word", "forty_hword_two", "4_hnum_2"]),
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    Some(&[0, 2, 6]),
  )
}
