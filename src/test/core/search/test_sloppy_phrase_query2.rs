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
use crate::core::index::term::Term;
use crate::core::search::multi_phrase_query;
use crate::core::search::multi_phrase_query::MultiPhraseQuery;
use crate::core::search::phrase_query::{Builder, PhraseQuery};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::search::search_equivalence_test_base::{
  SearchEquivalenceTestBase, SearchEquivalenceTestBaseMeta,
};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::Rng;
use rand_chacha::rand_core::SeedableRng;
use std::sync::LazyLock;

/// Randomized checks for phrase queries with slop.
pub struct TestSloppyPhraseQuery2 {
  meta: SearchEquivalenceTestBaseMeta,
}

static CONTEXT: LazyLock<TestSloppyPhraseQuery2> = LazyLock::new(|| {
  let mut random = random();
  TestSloppyPhraseQuery2 {
    meta: SearchEquivalenceTestBaseMeta::new(&mut random)
      .expect("failed to initialize TestSloppyPhraseQuery2"),
  }
});

impl TestSloppyPhraseQuery2 {
  fn new<R>(_random: &mut R) -> &'static Self
  where
    R: Rng + ?Sized,
  {
    &CONTEXT
  }
}
impl SearchEquivalenceTestBase for TestSloppyPhraseQuery2 {
  fn get_meta(&self) -> &SearchEquivalenceTestBaseMeta {
    &self.meta
  }
}
#[test]
/// All matches for `"A B"~N` must also match with slop `N + 1`.
fn test_increasing_sloppiness() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  for i in 0..10 {
    let q1 = PhraseQuery::from_bytes(i, t1.field(), [t1.bytes().clone(), t2.bytes().clone()])?;
    let q2 = PhraseQuery::from_bytes(i + 1, t1.field(), [t1.bytes().clone(), t2.bytes().clone()])?;
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

#[test]
/// Checks the two-term inclusion property with gaps between positions.
fn test_increasing_sloppiness_with_holes() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  for i in 0..10 {
    let mut builder = Builder::new();
    builder.add(t1.clone(), 0)?;
    builder.add(t2.clone(), 2)?;
    builder.set_slop(i);
    let q1 = builder.clone().build()?;
    builder.set_slop(i + 1);
    let q2 = builder.build()?;
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

#[test]
/// All matches for `"A B C"~N` must also match with slop `N + 1`.
fn test_increasing_sloppiness3() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let t3 = case.random_term(&mut random);
  for i in 0..10 {
    let q1 = PhraseQuery::from_bytes(
      i,
      t1.field(),
      [t1.bytes().clone(), t2.bytes().clone(), t3.bytes().clone()],
    )?
    .into();
    let q2 = PhraseQuery::from_bytes(
      i + 1,
      t1.field(),
      [t1.bytes().clone(), t2.bytes().clone(), t3.bytes().clone()],
    )?
    .into();
    case.assert_subset_of(&mut random, &q1, &q2)?;
    case.assert_subset_of(&mut random, &q1, &q2)?;
  }
  Ok(())
}

#[test]
/// Checks the three-term inclusion property with gaps between positions.
fn test_increasing_sloppiness3_with_holes() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let t1 = case.random_term(&mut random);
  let t2 = case.random_term(&mut random);
  let t3 = case.random_term(&mut random);
  let pos1 = 1 + random.random_range(0..3);
  let pos2 = pos1 + 1 + random.random_range(0..3);
  for i in 0..10 {
    let mut builder = Builder::new();
    builder.add(t1.clone(), 0)?;
    builder.add(t2.clone(), pos1)?;
    builder.add(t3.clone(), pos2)?;
    builder.set_slop(i);
    let q1 = builder.clone().build()?;
    builder.set_slop(i + 1);
    let q2 = builder.build()?;
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

#[test]
/// All matches for `"A A"~N` must also match with slop `N + 1`.
fn test_repetitive_increasing_sloppiness() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let t = case.random_term(&mut random);
  for i in 0..10 {
    let q1 = PhraseQuery::from_bytes(i, t.field(), [t.bytes().clone(), t.bytes().clone()])?.into();
    let q2 =
      PhraseQuery::from_bytes(i + 1, t.field(), [t.bytes().clone(), t.bytes().clone()])?.into();
    case.assert_subset_of(&mut random, &q1, &q2)?;
  }
  Ok(())
}

#[test]
/// Checks repeated terms with gaps between positions as slop increases.
fn test_repetitive_increasing_sloppiness_with_holes() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let t = case.random_term(&mut random);
  for i in 0..10 {
    let mut builder = Builder::new();
    builder.add(t.clone(), 0)?;
    builder.add(t.clone(), 2)?;
    builder.set_slop(i);
    let q1 = builder.clone().build()?;
    builder.set_slop(i + 1);
    let q2 = builder.build()?;
    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }
  Ok(())
}

#[test]
/// All matches for `"A A A"~N` must also match with slop `N + 1`.
fn test_repetitive_increasing_sloppiness3() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let t = case.random_term(&mut random);
  for i in 0..10 {
    let q1 = PhraseQuery::from_bytes(
      i,
      t.field(),
      [t.bytes().clone(), t.bytes().clone(), t.bytes().clone()],
    )?
    .into();
    let q2 = PhraseQuery::from_bytes(
      i + 1,
      t.field(),
      [t.bytes().clone(), t.bytes().clone(), t.bytes().clone()],
    )?
    .into();
    case.assert_subset_of(&mut random, &q1, &q2)?;
    case.assert_subset_of(&mut random, &q1, &q2)?;
  }
  Ok(())
}

/// Repeats the preceding scenario with position increments.
#[test]
fn test_repetitive_increasing_sloppiness3_with_holes() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let t = case.random_term(&mut random);
  let pos1 = 1 + random.random_range(0..3);
  let pos2 = pos1 + 1 + random.random_range(0..3);
  for i in 0..10 {
    let mut builder = Builder::new();
    builder.add(t.clone(), 0)?;
    builder.add(t.clone(), pos1)?;
    builder.add(t.clone(), pos2)?;
    builder.set_slop(i);
    let q1 = builder.clone().build()?;
    builder.set_slop(i + 1);
    let q2 = builder.build()?;
    let q1 = q1.into();
    let q2 = q2.into();
    case.assert_subset_of(&mut random, &q1, &q2)?;
    case.assert_subset_of(&mut random, &q1, &q2)?;
  }
  Ok(())
}

#[test]
/// Increasing a random multi-phrase query's slop by one must preserve all matches.
fn test_random_increasing_sloppiness() -> Result<()> {
  let mut random = random();
  let case = TestSloppyPhraseQuery2::new(&mut random);
  let seed = random.random::<u64>();
  for i in 0..10 {
    let mut q1 = random_phrase_query(seed)?;
    let mut q2 = random_phrase_query(seed)?;
    let mut builder1 = multi_phrase_query::Builder::from_query(&q1);
    builder1.set_slop(i)?;
    let mut builder2 = multi_phrase_query::Builder::from_query(&q2);
    builder2.set_slop(i + 1)?;
    q1 = builder1.build();
    q2 = builder2.build();

    case.assert_subset_of(&mut random, &q1.into(), &q2.into())?;
  }

  Ok(())
}

fn random_phrase_query(seed: u64) -> Result<MultiPhraseQuery> {
  let mut random = ChaCha8Rng::seed_from_u64(seed);

  let length = TestUtil::next_int(&mut random, 2, 5);

  let mut pqb = MultiPhraseQuery::builder();
  let mut position = 0;

  for _ in 0..length {
    let depth = TestUtil::next_usize(&mut random, 1, 3);

    let mut terms = Vec::with_capacity(depth);
    for _ in 0..depth {
      let ch = TestUtil::next_int(&mut random, 'a' as i32, 'z' as i32) as u8 as char;
      terms.push(Term::from_text("field", ch.to_string()));
    }

    pqb.add_terms_with_position(terms, position)?;
    position += TestUtil::next_int(&mut random, 1, 3);
  }

  Ok(pqb.build())
}
