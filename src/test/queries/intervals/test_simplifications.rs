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

use crate::core::util::error::lucene_error::Result;
use crate::queries::intervals::{Intervals, IntervalsSourceEnum};

#[allow(dead_code)] // for quick search
struct TestSimplifications;

#[test]
fn test_string_phrases() -> Result<()> {
  // BLOCK(term) => term
  let actual = Intervals::phrase_terms(["term"])?;
  assert_eq!(IntervalsSourceEnum::from(Intervals::term("term")), actual);
  Ok(())
}

#[test]
fn test_source_phrases() -> Result<()> {
  let actual = Intervals::phrase([Intervals::term("term")])?;
  assert_eq!(IntervalsSourceEnum::from(Intervals::term("term")), actual);
  Ok(())
}

#[test]
fn test_ordered() -> Result<()> {
  // ORDERED(term) => term
  let actual = Intervals::ordered([Intervals::term("term")])?;
  assert_eq!(IntervalsSourceEnum::from(Intervals::term("term")), actual);
  Ok(())
}

#[test]
fn test_ordered_with_duplicates() -> Result<()> {
  let actual = Intervals::ordered([Intervals::term("term"), Intervals::term("term")])?;
  assert_eq!("ORDERED(term,term)", actual.to_string());
  let actual = Intervals::ordered([
    Intervals::term("term"),
    Intervals::term("term"),
    Intervals::term("bar"),
  ])?;
  assert_eq!("ORDERED(term,term,bar)", actual.to_string());
  Ok(())
}

#[test]
fn test_unordered() -> Result<()> {
  // UNORDERED(term) => term
  let actual = Intervals::unordered([Intervals::term("term")]);
  assert_eq!(IntervalsSourceEnum::from(Intervals::term("term")), actual);
  Ok(())
}

#[test]
fn test_unordered_with_duplicates() -> Result<()> {
  let actual = Intervals::unordered([Intervals::term("term"), Intervals::term("term")]);
  assert_eq!("UNORDERED(term,term)", actual.to_string());
  let actual = Intervals::unordered([
    Intervals::term("term"),
    Intervals::term("term"),
    Intervals::term("bar"),
  ]);
  assert_eq!("UNORDERED(term,term,bar)", actual.to_string());
  Ok(())
}

#[test]
fn test_unordered_overlaps() -> Result<()> {
  // UNORDERED_NO_OVERLAPS(term, term) => ORDERED(term, term)
  let actual = Intervals::unordered_no_overlaps(Intervals::term("term"), Intervals::term("term"))?;
  assert_eq!(
    Intervals::ordered([Intervals::term("term"), Intervals::term("term")])?,
    actual
  );
  Ok(())
}

#[test]
fn test_disjunction_singleton() -> Result<()> {
  let actual = Intervals::or([Intervals::term("a")]);
  assert_eq!(IntervalsSourceEnum::from(Intervals::term("a")), actual);
  Ok(())
}

#[test]
fn test_disjunction_removes_duplicates() -> Result<()> {
  // or(a, b, a) => or(a, b)
  let actual = Intervals::or([
    Intervals::term("a"),
    Intervals::term("b"),
    Intervals::term("a"),
  ]);
  assert_eq!(
    Intervals::or([Intervals::term("a"), Intervals::term("b")]),
    actual
  );
  Ok(())
}

#[test]
fn test_phrase_simplification() -> Result<()> {
  // BLOCK(BLOCK(a, b), c) => BLOCK(a, b, c)
  let actual = Intervals::phrase([
    Intervals::phrase([Intervals::term("a"), Intervals::term("b")])?,
    Intervals::term("c").into(),
  ])?;
  assert_eq!(
    Intervals::phrase([
      Intervals::term("a"),
      Intervals::term("b"),
      Intervals::term("c")
    ])?,
    actual
  );

  // BLOCK(a, BLOCK(b, BLOCK(c, d))) => BLOCK(a, b, c, d)
  let actual = Intervals::phrase([
    Intervals::term("a").into(),
    Intervals::phrase([
      Intervals::term("b").into(),
      Intervals::phrase([Intervals::term("c"), Intervals::term("d")])?,
    ])?,
  ])?;
  assert_eq!(
    Intervals::phrase([
      Intervals::term("a"),
      Intervals::term("b"),
      Intervals::term("c"),
      Intervals::term("d")
    ])?,
    actual
  );
  Ok(())
}

#[test]
fn test_disjunction_simplification() -> Result<()> {
  // or(a, or(b, or(c, d))) => or(a, b, c, d)
  let actual = Intervals::or([
    Intervals::term("a").into(),
    Intervals::or([
      Intervals::term("b").into(),
      Intervals::or([Intervals::term("c"), Intervals::term("d")]),
    ]),
  ]);
  assert_eq!(
    Intervals::or([
      Intervals::term("a"),
      Intervals::term("b"),
      Intervals::term("c"),
      Intervals::term("d")
    ]),
    actual
  );
  Ok(())
}

#[test]
fn test_min_should_match_simplifications() -> Result<()> {
  let expected = Intervals::unordered([Intervals::term("a"), Intervals::term("b")]);
  assert_eq!(
    expected,
    Intervals::at_least(2, [Intervals::term("a"), Intervals::term("b")])
  );

  assert_eq!(
    "NOMATCH(Too few sources to match minimum of [3]: [a, b])",
    Intervals::at_least(3, [Intervals::term("a"), Intervals::term("b")]).to_string()
  );
  Ok(())
}
