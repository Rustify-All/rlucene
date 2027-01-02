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
use crate::analysis::common::analysis_impl::miscellaneous::type_as_synonym_filter::TypeAsSynonymFilter;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents1;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::with_range;
use std::collections::HashSet;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestTypeAsSynonymFilter;

// Each type produces a synonym at the original position and offsets, including the default type
// "word".
#[test]
fn test_simple() -> Result<()> {
  let mut token = with_range(Some("foo"), 0, 2)?;
  token.set_type("bar")?;
  let mut token2 = with_range(Some("foo"), 4, 6)?;
  token2.set_flags(5)?;
  let mut ts = TypeAsSynonymFilter::new(CannedTokenStream::new(vec![token, token2]));
  // The default type is "word". By default all flags transfer to the synonym.
  assert_token_stream_contents1(
    &mut ts,
    &["foo", "bar", "foo", "word"],
    Some(&[0, 0, 4, 4]),
    Some(&[2, 2, 6, 6]),
    None,
    Some(&[1, 0, 1, 0]),
    None,
    None,
    None,
    None,
    false,
    None,
    Some(&[0, 0, 5, 5]),
  )
}
// The prefix applies only to the emitted synonym. Ignoring "word" and "ignoreme" keeps their
// original tokens in the stream.
#[test]
fn test_with_prefix_and_ignore() -> Result<()> {
  let mut tokens = vec![
    with_range(Some("foo"), 1, 3)?,
    with_range(Some("foo"), 5, 7)?,
    with_range(Some("foo"), 9, 11)?,
  ];
  tokens[0].set_type("bar")?;
  tokens[2].set_type("ignoreme")?;
  let mut ts = TypeAsSynonymFilter::with_options(
    CannedTokenStream::new(tokens),
    Some(Arc::from("pfx_")),
    Some(Arc::new(HashSet::from(["word".into(), "ignoreme".into()]))),
    0,
  );
  assert_token_stream_contents1(
    &mut ts,
    &["foo", "pfx_bar", "foo", "foo"],
    Some(&[1, 1, 5, 9]),
    Some(&[3, 3, 7, 11]),
    None,
    Some(&[1, 0, 1, 1]),
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}
// The original keeps all three flag bits. The mask passes only bits 0 and 2 to its synonym.
#[test]
fn test_flag_mask() -> Result<()> {
  let mut token = with_range(Some("foo"), 0, 2)?;
  token.set_type("bar")?;
  token.set_flags(7)?;
  let token2 = with_range(Some("foo"), 4, 6)?;
  let mut ts = TypeAsSynonymFilter::with_options(
    CannedTokenStream::new(vec![token, token2]),
    Some(Arc::from("")),
    Some(Arc::new(HashSet::new())),
    5,
  );
  assert_token_stream_contents1(
    &mut ts,
    &["foo", "bar", "foo", "word"],
    Some(&[0, 0, 4, 4]),
    Some(&[2, 2, 6, 6]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    Some(&[7, 5, 0, 0]),
  )
}
