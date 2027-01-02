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
use crate::analysis::common::analysis_impl::miscellaneous::drop_if_flagged_filter_factory::DropIfFlaggedFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents1;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::{Token, new};

#[allow(dead_code)] // for quick search
struct TestDropIfFlaggedFilterFactory;

#[test]
fn test_factory() -> Result<()> {
  let stream = CannedTokenStream::new(vec![token("foo", 1, 0, 2)?, token("bar", 3, 4, 6)?]);
  // The factory reads dropFlags. Passing flags leaves the default mask of 2 in effect, so only
  // "bar" has the required bit.
  let factory = token_filter_factory(DropIfFlaggedFilterFactory::new, &["flags", "2"])?;
  let mut stream = factory.create(stream);
  assert_token_stream_contents1(
    &mut stream,
    &["foo"],
    None,
    None,
    Some(&["word"]),
    Some(&[1]),
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}

fn token(term: &str, flags: i32, start: i32, end: i32) -> Result<Token> {
  let mut token = new()?;
  token.set_empty()?.append_str(Some(term))?;
  token.set_flags(flags)?;
  token.set_offset(start, end)?;
  Ok(token)
}
