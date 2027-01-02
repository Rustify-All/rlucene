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
use crate::analysis::common::analysis_impl::shingle::fixed_shingle_filter::FixedShingleFilter;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::graph::graph_token_stream_finite_strings::GraphTokenStreamFiniteStrings;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents1, assert_token_stream_contents12,
};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::{with_all, with_pos_inc, with_range};
#[allow(dead_code)] // for quick search
struct TestFixedShingleFilter;
#[test]
fn test_bi_gram_filter() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("please"), 0, 6)?,
    with_range(Some("divide"), 7, 13)?,
    with_range(Some("this"), 14, 18)?,
    with_range(Some("sentence"), 19, 27)?,
    with_range(Some("into"), 28, 32)?,
    with_range(Some("shingles"), 33, 41)?,
  ]);
  let mut filter = FixedShingleFilter::new(ts, 2)?;
  assert_token_stream_contents1(
    &mut filter,
    &[
      "please divide",
      "divide this",
      "this sentence",
      "sentence into",
      "into shingles",
    ],
    Some(&[0, 7, 14, 19, 28]),
    Some(&[13, 18, 27, 32, 41]),
    Some(&["shingle", "shingle", "shingle", "shingle", "shingle"]),
    Some(&[1, 1, 1, 1, 1]),
    Some(&[1, 1, 1, 1, 1]),
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_bi_gram_filter_with_alt_separator() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("please"), 0, 6)?,
    with_range(Some("divide"), 7, 13)?,
    with_range(Some("this"), 14, 18)?,
    with_range(Some("sentence"), 19, 27)?,
    with_range(Some("into"), 28, 32)?,
    with_range(Some("shingles"), 33, 41)?,
  ]);
  let mut filter = FixedShingleFilter::with_options(ts, 2, "<SEP>", "_")?;
  assert_token_stream_contents1(
    &mut filter,
    &[
      "please<SEP>divide",
      "divide<SEP>this",
      "this<SEP>sentence",
      "sentence<SEP>into",
      "into<SEP>shingles",
    ],
    Some(&[0, 7, 14, 19, 28]),
    Some(&[13, 18, 27, 32, 41]),
    Some(&["shingle", "shingle", "shingle", "shingle", "shingle"]),
    Some(&[1, 1, 1, 1, 1]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_tri_gram_filter() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("please"), 0, 6)?,
    with_range(Some("divide"), 7, 13)?,
    with_range(Some("this"), 14, 18)?,
    with_range(Some("sentence"), 19, 27)?,
    with_range(Some("into"), 28, 32)?,
    with_range(Some("shingles"), 33, 41)?,
  ]);
  let mut filter = FixedShingleFilter::new(ts, 3)?;
  assert_token_stream_contents12(
    &mut filter,
    &[
      "please divide this",
      "divide this sentence",
      "this sentence into",
      "sentence into shingles",
    ],
  )
}
#[test]
fn test_shingle_size_greater_than_tokenstream_length() -> Result<()> {
  let mut ts = FixedShingleFilter::new(
    CannedTokenStream::new(vec![
      with_range(Some("please"), 0, 6)?,
      with_range(Some("divide"), 7, 13)?,
    ]),
    3,
  )?;
  ts.reset()?;
  assert!(!ts.increment_token()?);
  Ok(())
}
#[test]
fn test_with_stopwords() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("please"), 0, 6)?,
    with_range(Some("divide"), 7, 13)?,
    with_pos_inc("sentence", 2, 19, 27)?,
    with_pos_inc("shingles", 2, 33, 41)?,
  ]);
  let mut filter = FixedShingleFilter::new(ts, 3)?;
  assert_token_stream_contents1(
    &mut filter,
    &[
      "please divide _",
      "divide _ sentence",
      "sentence _ shingles",
    ],
    Some(&[0, 7, 19]),
    Some(&[13, 27, 41]),
    Some(&["shingle", "shingle", "shingle"]),
    Some(&[1, 1, 2]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_consecutive_stopwords() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_pos_inc("b", 2, 2, 3)?,
    with_range(Some("c"), 4, 5)?,
    with_range(Some("d"), 6, 7)?,
    with_pos_inc("b", 3, 12, 13)?,
    with_range(Some("c"), 14, 15)?,
  ]);
  let mut filter = FixedShingleFilter::new(ts, 4)?;
  assert_token_stream_contents1(
    &mut filter,
    &["b c d _", "c d _ _", "d _ _ b"],
    Some(&[2, 4, 6]),
    Some(&[7, 7, 13]),
    None,
    Some(&[2, 1, 1]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_trailing_stopwords() -> Result<()> {
  let ts = CannedTokenStream::with_offset_pos_inc(
    7,
    1,
    vec![
      with_range(Some("b"), 0, 1)?,
      with_range(Some("c"), 2, 3)?,
      with_range(Some("d"), 4, 5)?,
    ],
  );
  let mut filter = FixedShingleFilter::new(ts, 3)?;
  assert_token_stream_contents1(
    &mut filter,
    &["b c d", "c d _"],
    Some(&[0, 2]),
    Some(&[5, 5]),
    None,
    Some(&[1, 1]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_multiple_trailing_stopwords() -> Result<()> {
  let ts = CannedTokenStream::with_offset_pos_inc(
    9,
    2,
    vec![
      with_range(Some("b"), 0, 1)?,
      with_range(Some("c"), 2, 3)?,
      with_range(Some("d"), 4, 5)?,
    ],
  );
  let mut filter = FixedShingleFilter::new(ts, 3)?;
  assert_token_stream_contents1(
    &mut filter,
    &["b c d", "c d _", "d _ _"],
    Some(&[0, 2, 4]),
    Some(&[5, 5, 5]),
    None,
    Some(&[1, 1, 1]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_incoming_graphs() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("b"), 0, 1)?,
    with_pos_inc("a", 0, 0, 1)?,
    with_range(Some("c"), 2, 3)?,
    with_range(Some("b"), 4, 5)?,
    with_pos_inc("a", 0, 4, 5)?,
    with_range(Some("d"), 6, 7)?,
  ]);
  let mut filter = FixedShingleFilter::new(ts, 2)?;
  assert_token_stream_contents1(
    &mut filter,
    &["b c", "a c", "c b", "c a", "b d", "a d"],
    Some(&[0, 0, 2, 2, 4, 4]),
    Some(&[3, 3, 5, 5, 7, 7]),
    None,
    Some(&[1, 0, 1, 0, 1, 0]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_shingles_spanning_graphs() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("b"), 0, 1)?,
    with_pos_inc("a", 0, 0, 1)?,
    with_range(Some("c"), 2, 3)?,
    with_range(Some("b"), 4, 5)?,
    with_pos_inc("a", 0, 4, 5)?,
    with_range(Some("d"), 6, 7)?,
  ]);
  let mut filter = FixedShingleFilter::new(ts, 3)?;
  assert_token_stream_contents1(
    &mut filter,
    &["b c b", "b c a", "a c b", "a c a", "c b d", "c a d"],
    Some(&[0, 0, 0, 0, 2, 2]),
    Some(&[5, 5, 5, 5, 7, 7]),
    None,
    Some(&[1, 0, 0, 0, 1, 0]),
    None,
    None,
    None,
    None,
    true,
    None,
    None,
  )
}
#[test]
fn test_trailing_graphs_of_differing_lengths() -> Result<()> {
  let ts = CannedTokenStream::new(vec![
    with_range(Some("a"), 0, 1)?,
    with_all("b", 1, 2, 3, 3)?,
    with_pos_inc("c", 0, 2, 3)?,
    with_range(Some("d"), 2, 3)?,
    with_range(Some("e"), 2, 3)?,
    with_range(Some("f"), 4, 5)?,
  ]);
  let mut filter = FixedShingleFilter::new(ts, 3)?;
  assert_token_stream_contents12(&mut filter, &["a b f", "a c d", "c d e", "d e f"])
}
#[test]
fn test_parameter_limits() -> Result<()> {
  let e = FixedShingleFilter::new(CannedTokenStream::new(vec![]), 1)
    .err()
    .expect("invalid shingle size");
  let LuceneErrorKind::IllegalArgument(err) = e.kind() else {
    panic!("{e}")
  };
  assert_eq!("Shingle size must be between 2 and 4, got 1", err.message);
  let e = FixedShingleFilter::new(CannedTokenStream::new(vec![]), 5)
    .err()
    .expect("invalid shingle size");
  let LuceneErrorKind::IllegalArgument(err) = e.kind() else {
    panic!("{e}")
  };
  assert_eq!("Shingle size must be between 2 and 4, got 5", err.message);
  Ok(())
}
#[test]
fn test_with_graph_input() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    with_range(Some("fuz"), 0, 3)?,
    with_all("foo", 1, 4, 6, 2)?,
    with_pos_inc("bar", 0, 4, 6)?,
    with_pos_inc("baz", 1, 4, 6)?,
  ]);
  let graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;
  let mut it = graph.get_finite_strings()?;
  assert_token_stream_contents12(
    &mut FixedShingleFilter::new(it.next().expect("first path")?, 2)?,
    &["fuz foo"],
  )?;
  assert_token_stream_contents12(
    &mut FixedShingleFilter::new(it.next().expect("second path")?, 2)?,
    &["fuz bar", "bar baz"],
  )
}
