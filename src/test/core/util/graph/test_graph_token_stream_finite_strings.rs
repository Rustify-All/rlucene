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
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::term::Term;
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::graph::graph_token_stream_finite_strings::GraphTokenStreamFiniteStrings;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::{self, Token};

fn token(term: &str, pos_inc: i32, pos_length: i32) -> Result<Token> {
  token::with_all(term, pos_inc, 0, term.len() as i32, pos_length)
}

fn assert_token_stream<S>(
  stream: Option<Result<S>>,
  terms: &[&str],
  increments: &[i32],
) -> Result<()>
where
  S: TokenStream<Attrs = Attributes>,
{
  // Require a token stream and one expected position increment per term.
  let mut stream = stream.expect("expected a token stream")?;
  assert_eq!(terms.len(), increments.len());

  let mut offset = 0;
  while stream.increment_token()? {
    // Verify the term and increment.
    assert!(offset < terms.len());
    let attributes = stream.get_attribute_source();
    let term: String = attributes.buffer()?[..attributes.length()?]
      .iter()
      .collect();
    assert_eq!(terms[offset], term.as_str());
    assert_eq!(increments[offset], attributes.get_position_increment()?);
    // We always output linear token streams.
    assert_eq!(1, attributes.get_position_length()?);
    offset += 1;
  }

  // Make sure we processed all items.
  assert_eq!(terms.len(), offset);
  Ok(())
}

#[test]
fn test_illegal_state() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![token("a", 0, 1)?, token("b", 1, 1)?]);
  let result = GraphTokenStreamFiniteStrings::new(&mut ts)
    .and_then(|graph| graph.get_finite_strings().map(|_| ()));
  let error = result.expect_err("first token must advance the position");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalState(_)));
  Ok(())
}

#[test]
fn test_empty() -> Result<()> {
  let mut ts = CannedTokenStream::new(Vec::new());
  let graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;
  let mut it = graph.get_finite_strings()?;
  assert!(it.next().is_none());
  assert!(graph.articulation_points()?.is_empty());
  Ok(())
}

#[test]
fn test_single_graph() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    token("fast", 1, 1)?,
    token("wi", 1, 1)?,
    token("wifi", 0, 2)?,
    token("fi", 1, 1)?,
    token("network", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["fast", "wi", "fi", "network"], &[1, 1, 1, 1])?;
  assert_token_stream(it.next(), &["fast", "wifi", "network"], &[1, 1, 1])?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([1, 3], points.as_slice());

  assert!(!graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 1)?;
  assert_token_stream(it.next(), &["fast"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 0)?;
  assert_eq!([Term::new("field", "fast")], terms.as_slice());

  assert!(graph.has_side_path(1)?);
  let mut it = graph.get_finite_strings_with_start_end(1, 3)?;
  assert_token_stream(it.next(), &["wi", "fi"], &[1, 1])?;
  assert_token_stream(it.next(), &["wifi"], &[1])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(3)?);
  let mut it = graph.get_finite_strings_with_start_end(3, -1)?;
  assert_token_stream(it.next(), &["network"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 3)?;
  assert_eq!([Term::new("field", "network")], terms.as_slice());
  Ok(())
}

#[test]
fn test_single_graph_with_gap() -> Result<()> {
  // "hey the fast wifi network", where "the" removed
  let mut ts = CannedTokenStream::new(vec![
    token("hey", 1, 1)?,
    token("fast", 2, 1)?,
    token("wi", 1, 1)?,
    token("wifi", 0, 2)?,
    token("fi", 1, 1)?,
    token("network", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(
    it.next(),
    &["hey", "fast", "wi", "fi", "network"],
    &[1, 2, 1, 1, 1],
  )?;
  assert_token_stream(
    it.next(),
    &["hey", "fast", "wifi", "network"],
    &[1, 2, 1, 1],
  )?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([1, 2, 4], points.as_slice());

  assert!(!graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 1)?;
  assert_token_stream(it.next(), &["hey"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 0)?;
  assert_eq!([Term::new("field", "hey")], terms.as_slice());

  assert!(!graph.has_side_path(1)?);
  let mut it = graph.get_finite_strings_with_start_end(1, 2)?;
  assert_token_stream(it.next(), &["fast"], &[2])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 1)?;
  assert_eq!([Term::new("field", "fast")], terms.as_slice());

  assert!(graph.has_side_path(2)?);
  let mut it = graph.get_finite_strings_with_start_end(2, 4)?;
  assert_token_stream(it.next(), &["wi", "fi"], &[1, 1])?;
  assert_token_stream(it.next(), &["wifi"], &[1])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(4)?);
  let mut it = graph.get_finite_strings_with_start_end(4, -1)?;
  assert_token_stream(it.next(), &["network"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 4)?;
  assert_eq!([Term::new("field", "network")], terms.as_slice());
  Ok(())
}

#[test]
fn test_graph_and_gap_same_token() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    token("fast", 1, 1)?,
    token("wi", 2, 1)?,
    token("wifi", 0, 2)?,
    token("fi", 1, 1)?,
    token("network", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["fast", "wi", "fi", "network"], &[1, 2, 1, 1])?;
  assert_token_stream(it.next(), &["fast", "wifi", "network"], &[1, 2, 1])?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([1, 3], points.as_slice());

  assert!(!graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 1)?;
  assert_token_stream(it.next(), &["fast"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 0)?;
  assert_eq!([Term::new("field", "fast")], terms.as_slice());

  assert!(graph.has_side_path(1)?);
  let mut it = graph.get_finite_strings_with_start_end(1, 3)?;
  assert_token_stream(it.next(), &["wi", "fi"], &[2, 1])?;
  assert_token_stream(it.next(), &["wifi"], &[2])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(3)?);
  let mut it = graph.get_finite_strings_with_start_end(3, -1)?;
  assert_token_stream(it.next(), &["network"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 3)?;
  assert_eq!([Term::new("field", "network")], terms.as_slice());
  Ok(())
}

#[test]
fn test_graph_and_gap_same_token_term() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    token("a", 1, 1)?,
    token("b", 1, 1)?,
    token("c", 2, 1)?,
    token("a", 0, 2)?,
    token("d", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["a", "b", "c", "d"], &[1, 1, 2, 1])?;
  assert_token_stream(it.next(), &["a", "b", "a"], &[1, 1, 2])?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([1, 2], points.as_slice());

  assert!(!graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 1)?;
  assert_token_stream(it.next(), &["a"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 0)?;
  assert_eq!([Term::new("field", "a")], terms.as_slice());

  assert!(!graph.has_side_path(1)?);
  let mut it = graph.get_finite_strings_with_start_end(1, 2)?;
  assert_token_stream(it.next(), &["b"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 1)?;
  assert_eq!([Term::new("field", "b")], terms.as_slice());

  assert!(graph.has_side_path(2)?);
  let mut it = graph.get_finite_strings_with_start_end(2, -1)?;
  assert_token_stream(it.next(), &["c", "d"], &[2, 1])?;
  assert_token_stream(it.next(), &["a"], &[2])?;
  assert!(it.next().is_none());
  drop(it);
  Ok(())
}

#[test]
fn test_stacked_graph() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    token("fast", 1, 1)?,
    token("wi", 1, 1)?,
    token("wifi", 0, 2)?,
    token("wireless", 0, 2)?,
    token("fi", 1, 1)?,
    token("network", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["fast", "wi", "fi", "network"], &[1, 1, 1, 1])?;
  assert_token_stream(it.next(), &["fast", "wifi", "network"], &[1, 1, 1])?;
  assert_token_stream(it.next(), &["fast", "wireless", "network"], &[1, 1, 1])?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([1, 3], points.as_slice());

  assert!(!graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 1)?;
  assert_token_stream(it.next(), &["fast"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 0)?;
  assert_eq!([Term::new("field", "fast")], terms.as_slice());

  assert!(graph.has_side_path(1)?);
  let mut it = graph.get_finite_strings_with_start_end(1, 3)?;
  assert_token_stream(it.next(), &["wi", "fi"], &[1, 1])?;
  assert_token_stream(it.next(), &["wifi"], &[1])?;
  assert_token_stream(it.next(), &["wireless"], &[1])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(3)?);
  let mut it = graph.get_finite_strings_with_start_end(3, -1)?;
  assert_token_stream(it.next(), &["network"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 3)?;
  assert_eq!([Term::new("field", "network")], terms.as_slice());
  Ok(())
}

#[test]
fn test_stacked_graph_with_gap() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    token("fast", 1, 1)?,
    token("wi", 2, 1)?,
    token("wifi", 0, 2)?,
    token("wireless", 0, 2)?,
    token("fi", 1, 1)?,
    token("network", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["fast", "wi", "fi", "network"], &[1, 2, 1, 1])?;
  assert_token_stream(it.next(), &["fast", "wifi", "network"], &[1, 2, 1])?;
  assert_token_stream(it.next(), &["fast", "wireless", "network"], &[1, 2, 1])?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([1, 3], points.as_slice());

  assert!(!graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 1)?;
  assert_token_stream(it.next(), &["fast"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 0)?;
  assert_eq!([Term::new("field", "fast")], terms.as_slice());

  assert!(graph.has_side_path(1)?);
  let mut it = graph.get_finite_strings_with_start_end(1, 3)?;
  assert_token_stream(it.next(), &["wi", "fi"], &[2, 1])?;
  assert_token_stream(it.next(), &["wifi"], &[2])?;
  assert_token_stream(it.next(), &["wireless"], &[2])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(3)?);
  let mut it = graph.get_finite_strings_with_start_end(3, -1)?;
  assert_token_stream(it.next(), &["network"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 3)?;
  assert_eq!([Term::new("field", "network")], terms.as_slice());
  Ok(())
}

#[test]
fn test_stacked_graph_with_repeat() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    token("ny", 1, 4)?,
    token("new", 0, 1)?,
    token("new", 0, 3)?,
    token("york", 1, 1)?,
    token("city", 1, 2)?,
    token("york", 1, 1)?,
    token("is", 1, 1)?,
    token("great", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["ny", "is", "great"], &[1, 1, 1])?;
  assert_token_stream(
    it.next(),
    &["new", "york", "city", "is", "great"],
    &[1, 1, 1, 1, 1],
  )?;
  assert_token_stream(it.next(), &["new", "york", "is", "great"], &[1, 1, 1, 1])?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([4, 5], points.as_slice());

  assert!(graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 4)?;
  assert_token_stream(it.next(), &["ny"], &[1])?;
  assert_token_stream(it.next(), &["new", "york", "city"], &[1, 1, 1])?;
  assert_token_stream(it.next(), &["new", "york"], &[1, 1])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(4)?);
  let mut it = graph.get_finite_strings_with_start_end(4, 5)?;
  assert_token_stream(it.next(), &["is"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 4)?;
  assert_eq!([Term::new("field", "is")], terms.as_slice());

  assert!(!graph.has_side_path(5)?);
  let mut it = graph.get_finite_strings_with_start_end(5, -1)?;
  assert_token_stream(it.next(), &["great"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 5)?;
  assert_eq!([Term::new("field", "great")], terms.as_slice());
  Ok(())
}

#[test]
fn test_graph_with_regular_synonym() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    token("fast", 1, 1)?,
    token("speedy", 0, 1)?,
    token("wi", 1, 1)?,
    token("wifi", 0, 2)?,
    token("fi", 1, 1)?,
    token("network", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["fast", "wi", "fi", "network"], &[1, 1, 1, 1])?;
  assert_token_stream(it.next(), &["fast", "wifi", "network"], &[1, 1, 1])?;
  assert_token_stream(it.next(), &["speedy", "wi", "fi", "network"], &[1, 1, 1, 1])?;
  assert_token_stream(it.next(), &["speedy", "wifi", "network"], &[1, 1, 1])?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([1, 3], points.as_slice());

  assert!(!graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 1)?;
  assert_token_stream(it.next(), &["fast"], &[1])?;
  assert_token_stream(it.next(), &["speedy"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 0)?;
  assert_eq!(
    [Term::new("field", "fast"), Term::new("field", "speedy")],
    terms.as_slice()
  );

  assert!(graph.has_side_path(1)?);
  let mut it = graph.get_finite_strings_with_start_end(1, 3)?;
  assert_token_stream(it.next(), &["wi", "fi"], &[1, 1])?;
  assert_token_stream(it.next(), &["wifi"], &[1])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(3)?);
  let mut it = graph.get_finite_strings_with_start_end(3, -1)?;
  assert_token_stream(it.next(), &["network"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 3)?;
  assert_eq!([Term::new("field", "network")], terms.as_slice());
  Ok(())
}

#[test]
fn test_multi_graph() -> Result<()> {
  let mut ts = CannedTokenStream::new(vec![
    token("turbo", 1, 1)?,
    token("fast", 0, 2)?,
    token("charged", 1, 1)?,
    token("wi", 1, 1)?,
    token("wifi", 0, 2)?,
    token("fi", 1, 1)?,
    token("network", 1, 1)?,
  ]);

  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(
    it.next(),
    &["turbo", "charged", "wi", "fi", "network"],
    &[1, 1, 1, 1, 1],
  )?;
  assert_token_stream(
    it.next(),
    &["turbo", "charged", "wifi", "network"],
    &[1, 1, 1, 1],
  )?;
  assert_token_stream(it.next(), &["fast", "wi", "fi", "network"], &[1, 1, 1, 1])?;
  assert_token_stream(it.next(), &["fast", "wifi", "network"], &[1, 1, 1])?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([2, 4], points.as_slice());

  assert!(graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 2)?;
  assert_token_stream(it.next(), &["turbo", "charged"], &[1, 1])?;
  assert_token_stream(it.next(), &["fast"], &[1])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(graph.has_side_path(2)?);
  let mut it = graph.get_finite_strings_with_start_end(2, 4)?;
  assert_token_stream(it.next(), &["wi", "fi"], &[1, 1])?;
  assert_token_stream(it.next(), &["wifi"], &[1])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(4)?);
  let mut it = graph.get_finite_strings_with_start_end(4, -1)?;
  assert_token_stream(it.next(), &["network"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 4)?;
  assert_eq!([Term::new("field", "network")], terms.as_slice());
  Ok(())
}

#[test]
fn test_multiple_side_paths() -> Result<()> {
  // 0   1        2    3         4    5  6         7  8
  // the ny:4/new york wifi:5/wi fi:4 [] wifi:2/wi fi network
  let mut ts = CannedTokenStream::new(vec![
    token("the", 1, 1)?,
    token("ny", 1, 4)?,
    token("new", 0, 1)?,
    token("york", 1, 1)?,
    token("wifi", 1, 5)?,
    token("wi", 0, 1)?,
    token("fi", 1, 4)?,
    token("wifi", 2, 2)?,
    token("wi", 0, 1)?,
    token("fi", 1, 1)?,
    token("network", 1, 1)?,
  ]);
  let mut graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["the", "ny", "wifi", "network"], &[1, 1, 2, 1])?;
  assert_token_stream(
    it.next(),
    &["the", "ny", "wi", "fi", "network"],
    &[1, 1, 2, 1, 1],
  )?;
  assert_token_stream(
    it.next(),
    &["the", "new", "york", "wifi", "network"],
    &[1, 1, 1, 1, 1],
  )?;
  assert_token_stream(
    it.next(),
    &["the", "new", "york", "wi", "fi", "network"],
    &[1, 1, 1, 1, 1, 1],
  )?;
  assert!(it.next().is_none());
  drop(it);

  let points = graph.articulation_points()?;
  assert_eq!([1, 7], points.as_slice());

  assert!(!graph.has_side_path(0)?);
  let mut it = graph.get_finite_strings_with_start_end(0, 1)?;
  assert_token_stream(it.next(), &["the"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 0)?;
  assert_eq!([Term::new("field", "the")], terms.as_slice());

  assert!(graph.has_side_path(1)?);
  let mut it = graph.get_finite_strings_with_start_end(1, 7)?;
  assert_token_stream(it.next(), &["ny", "wifi"], &[1, 2])?;
  assert_token_stream(it.next(), &["ny", "wi", "fi"], &[1, 2, 1])?;
  assert_token_stream(it.next(), &["new", "york", "wifi"], &[1, 1, 1])?;
  assert_token_stream(it.next(), &["new", "york", "wi", "fi"], &[1, 1, 1, 1])?;
  assert!(it.next().is_none());
  drop(it);

  assert!(!graph.has_side_path(7)?);
  let mut it = graph.get_finite_strings_with_start_end(7, -1)?;
  assert_token_stream(it.next(), &["network"], &[1])?;
  assert!(it.next().is_none());
  drop(it);
  let terms = graph.get_terms_with_field("field", 7)?;
  assert_eq!([Term::new("field", "network")], terms.as_slice());
  Ok(())
}

#[test]
fn test_side_path_with_gap() -> Result<()> {
  // 0    1               2  3  4             5
  // king alfred:4/alfred [] [] great/awesome ruled
  let mut cts = CannedTokenStream::new(vec![
    token("king", 1, 1)?,
    token("alfred", 1, 4)?,
    token("alfred", 0, 1)?,
    token("great", 3, 1)?,
    token("awesome", 0, 1)?,
    token("ruled", 1, 1)?,
  ]);
  let graph = GraphTokenStreamFiniteStrings::new(&mut cts)?;
  let mut it = graph.get_finite_strings()?;
  assert_token_stream(it.next(), &["king", "alfred", "ruled"], &[1, 1, 1])?;
  assert_token_stream(
    it.next(),
    &["king", "alfred", "great", "ruled"],
    &[1, 1, 3, 1],
  )?;
  assert_token_stream(
    it.next(),
    &["king", "alfred", "awesome", "ruled"],
    &[1, 1, 3, 1],
  )?;
  assert!(it.next().is_none());
  Ok(())
}

#[test]
fn test_multiple_side_paths_with_gaps() -> Result<()> {
  // king alfred:4/alfred [] [] saxons:3 [] wessex ruled
  let mut cts = CannedTokenStream::new(vec![
    token("king", 1, 1)?,
    token("alfred", 1, 4)?,
    token("alfred", 0, 1)?,
    token("saxons", 3, 3)?,
    token("wessex", 2, 1)?,
    token("ruled", 1, 1)?,
  ]);
  let graph = GraphTokenStreamFiniteStrings::new(&mut cts)?;
  let mut it = graph.get_finite_strings()?;
  assert_token_stream(
    it.next(),
    &["king", "alfred", "wessex", "ruled"],
    &[1, 1, 2, 1],
  )?;
  assert_token_stream(
    it.next(),
    &["king", "alfred", "saxons", "ruled"],
    &[1, 1, 3, 1],
  )?;
  assert!(it.next().is_none());
  Ok(())
}

#[test]
fn test_long_token_stream_stack_overflow_error() -> Result<()> {
  let mut tokens = vec![
    token("fast", 1, 1)?,
    token("wi", 1, 1)?,
    token("wifi", 0, 2)?,
    token("fi", 1, 1)?,
  ];

  // Add in too many tokens to get a high depth graph
  for _ in 0..=1024 {
    tokens.push(token("network", 1, 1)?);
  }

  let mut ts = CannedTokenStream::new(tokens);
  let graph = GraphTokenStreamFiniteStrings::new(&mut ts)?;

  let error = graph.articulation_points().expect_err("graph is too deep");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
