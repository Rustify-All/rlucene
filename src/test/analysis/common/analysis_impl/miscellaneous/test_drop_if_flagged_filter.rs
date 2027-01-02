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
use crate::analysis::common::analysis_impl::miscellaneous::drop_if_flagged_filter::DropIfFlaggedFilter;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents1;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::with_range;

#[allow(dead_code)] // for quick search
struct TestDropIfFlaggedFilter;

// Mask 0b101 requires both bits. Only the token with flags 0b111 matches it.
#[test]
fn test_dropped() -> Result<()> {
  let mut tokens = vec![
    with_range(Some("foo"), 0, 2)?,
    with_range(Some("bar"), 4, 6)?,
    with_range(Some("baz"), 8, 10)?,
    with_range(Some("bam"), 12, 14)?,
  ];
  for (token, flags) in tokens.iter_mut().zip([0, 1, 2, 7]) {
    token.set_flags(flags)?;
  }
  let mut ts = DropIfFlaggedFilter::new(CannedTokenStream::new(tokens), 5);
  assert_token_stream_contents1(
    &mut ts,
    &["foo", "bar", "baz"],
    Some(&[0, 4, 8]),
    Some(&[2, 6, 10]),
    None,
    Some(&[1, 1, 1]),
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}

// Mask 0b100 removes the first and last tokens. The first survivor inherits the skipped position.
#[test]
fn test_dropped_first() -> Result<()> {
  let mut tokens = vec![
    with_range(Some("foo"), 0, 2)?,
    with_range(Some("bar"), 4, 6)?,
    with_range(Some("baz"), 8, 10)?,
    with_range(Some("bam"), 12, 14)?,
  ];
  for (token, flags) in tokens.iter_mut().zip([4, 1, 2, 7]) {
    token.set_flags(flags)?;
  }
  let mut ts = DropIfFlaggedFilter::new(CannedTokenStream::new(tokens), 4);
  assert_token_stream_contents1(
    &mut ts,
    &["bar", "baz"],
    Some(&[4, 8]),
    Some(&[6, 10]),
    None,
    Some(&[2, 1]),
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}
