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

use super::span_test_util::{
  assert_finished, assert_next, span_near_ordered_query, span_near_ordered_query_with_clauses,
  span_near_unordered_query, span_near_unordered_query_with_clauses, span_not_query_with_pre_post,
  span_or_query, span_term_query,
};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::field_type::FieldType;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::leaf_reader::LRPosting;
use crate::core::index::term::Term;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::query::Query;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::term_query::TermQuery;
use crate::core::store::directory::{DirEnum, Directory};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
use crate::queries::span::span_query::{SpanQueryEnum, SpanQuerySpans};
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::lucene_test_case::{
  get_only_leaf_reader, new_directory_shared, new_index_writer_config_with_analyzer,
  new_log_merge_policy, new_searcher, new_string_field, new_text_field, random,
};
use crate::test_framework::core::util::{
  DefaultCRReader, DefaultIndexSearchCR, DefaultIndexSearchLR, DefaultLRReader,
};
use rand::Rng;
use std::collections::HashMap;
use std::sync::Arc;

const FIELD: &str = "field";

const DOC_FIELDS: [&str; 15] = [
  "w1 w2 w3 w4 w5",
  "w1 w3 w2 w3",
  "w1 xx w2 yy w3",
  "w1 w3 xx w2 yy w3",
  "u2 u2 u1",
  "u2 xx u2 u1",
  "u2 u2 xx u1",
  "u2 xx u2 yy u1",
  "u2 xx u1 u2",
  "u2 u1 xx u2",
  "u1 u2 xx u2",
  "t1 t2 t1 t3 t2 t3",
  "s2 s1 s1 xx xx s2 xx s2 xx s1 xx xx xx xx xx s2 xx",
  "r1 s11",
  "r1 s21",
];

struct TestSpans {
  searcher: DefaultIndexSearchLR,
  reader: DefaultCRReader,
  directory: Arc<DirEnum>,
}

impl TestSpans {
  fn set_up<R: Rng + ?Sized>(random: &mut R) -> Result<Self> {
    let directory = new_directory_shared(random)?;
    let analyzer = MockAnalyzer::new(random);
    let mut config = new_index_writer_config_with_analyzer(random, analyzer)?;
    config.set_merge_policy(new_log_merge_policy(random)?);
    let writer = RandomIndexWriter::with_config(random, directory.clone(), config);
    let mut field_to_type = HashMap::new();
    for value in DOC_FIELDS {
      let mut doc = Document::new();
      doc.add(new_text_field(
        random,
        FIELD,
        value,
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document(random, doc)?;
    }
    writer.force_merge(random, 1)?;
    let reader = writer.get_reader(random)?;
    writer.close(random)?;
    let searcher = new_searcher(random, get_only_leaf_reader(&reader)?)?;
    Ok(Self {
      searcher,
      reader,
      directory,
    })
  }

  fn tear_down(&self) -> Result<()> {
    self.reader.close()?;
    self.directory.close()
  }

  fn check_hits<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    query: Query,
    expected_docs: &[i32],
  ) -> Result<()> {
    CheckHits::check_hits(random, query, FIELD, &self.searcher, expected_docs)
  }

  fn ordered_slop_test_3_sq<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    q1: SpanQueryEnum,
    q2: SpanQueryEnum,
    q3: SpanQueryEnum,
    slop: i32,
    expected_docs: &[i32],
  ) -> Result<()> {
    let query = span_near_ordered_query_with_clauses(slop, [q1, q2, q3])?;
    self.check_hits(random, query.into(), expected_docs)
  }

  fn ordered_slop_test_3<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    slop: i32,
    expected_docs: &[i32],
  ) -> Result<()> {
    self.ordered_slop_test_3_sq(
      random,
      span_term_query(FIELD, "w1"),
      span_term_query(FIELD, "w2"),
      span_term_query(FIELD, "w3"),
      slop,
      expected_docs,
    )
  }

  fn ordered_slop_test_3_equal<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    slop: i32,
    expected_docs: &[i32],
  ) -> Result<()> {
    self.ordered_slop_test_3_sq(
      random,
      span_term_query(FIELD, "w1"),
      span_term_query(FIELD, "w3"),
      span_term_query(FIELD, "w3"),
      slop,
      expected_docs,
    )
  }

  fn ordered_slop_test_1_equal<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    slop: i32,
    expected_docs: &[i32],
  ) -> Result<()> {
    self.ordered_slop_test_3_sq(
      random,
      span_term_query(FIELD, "u2"),
      span_term_query(FIELD, "u2"),
      span_term_query(FIELD, "u1"),
      slop,
      expected_docs,
    )
  }

  fn or_spans(&self, terms: &[&str]) -> Result<Option<SpanQuerySpans<LRPosting<DefaultLRReader>>>> {
    let query = span_or_query(FIELD, terms)?;
    let weight = query.create_weight(&self.searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    weight.get_spans(&self.searcher.get_leaf_contexts()?[0], Postings::Positions)
  }

  fn span_count(
    &self,
    include: &str,
    slop: i32,
    exclude: &str,
    pre: i32,
    post: i32,
  ) -> Result<i32> {
    let include_terms = include
      .split(' ')
      .filter(|term| !term.is_empty())
      .collect::<Vec<_>>();
    let include_query = if include_terms.len() == 1 {
      span_term_query(FIELD, include)
    } else {
      span_near_ordered_query(FIELD, slop, &include_terms)?
    };
    let exclude_query = span_term_query(FIELD, exclude);
    let query = span_not_query_with_pre_post(include_query, exclude_query, pre, post)?;
    let weight = query.create_weight(&self.searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut count = 0;
    if let Some(mut spans) =
      weight.get_spans(&self.searcher.get_leaf_contexts()?[0], Postings::Positions)?
    {
      while spans.next_doc()? != NO_MORE_DOCS {
        while spans.next_start_position()? != NO_MORE_POSITIONS {
          count += 1;
        }
      }
    }
    Ok(count)
  }
}

#[test]
fn test_span_near_ordered_01() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3(&mut random, 0, &[0])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_02() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3(&mut random, 1, &[0, 1])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_03() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3(&mut random, 2, &[0, 1, 2])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_04() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3(&mut random, 3, &[0, 1, 2, 3])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_05() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3(&mut random, 4, &[0, 1, 2, 3])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_01() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3_equal(&mut random, 0, &[])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_02() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3_equal(&mut random, 1, &[1])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_03() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3_equal(&mut random, 2, &[1])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_04() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_3_equal(&mut random, 3, &[1, 3])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_11() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_1_equal(&mut random, 0, &[4])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_12() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_1_equal(&mut random, 0, &[4])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_13() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_1_equal(&mut random, 1, &[4, 5, 6])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_14() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_1_equal(&mut random, 2, &[4, 5, 6, 7])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_equal_15() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  test.ordered_slop_test_1_equal(&mut random, 3, &[4, 5, 6, 7])?;
  test.tear_down()
}

#[test]
fn test_span_near_ordered_overlap() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  let query = span_near_ordered_query(FIELD, 1, &["t1", "t2", "t3"])?;
  let weight = query.create_weight(&test.searcher, &ScoreMode::CompleteNoScores, 1.0)?;
  let mut spans = weight
    .get_spans(&test.searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("expected spans");

  assert_eq!(11, spans.next_doc()?, "first doc");
  assert_eq!(0, spans.next_start_position()?, "first start");
  assert_eq!(4, spans.end_position(), "first end");

  assert_eq!(2, spans.next_start_position()?, "second start");
  assert_eq!(6, spans.end_position(), "second end");

  assert_finished(Some(&mut spans))?;
  test.tear_down()
}

#[test]
fn test_span_near_un_ordered() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  // See http://www.gossamer-threads.com/lists/lucene/java-dev/52270 for discussion about this test.
  let near = span_near_unordered_query(FIELD, 0, &["u1", "u2"])?;
  let weight = near
    .clone()
    .create_weight(&test.searcher, &ScoreMode::CompleteNoScores, 1.0)?;
  let mut spans = weight
    .get_spans(&test.searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("expected spans");
  assert_next(&mut spans, 4, 1, 3)?;
  assert_next(&mut spans, 5, 2, 4)?;
  assert_next(&mut spans, 8, 2, 4)?;
  assert_next(&mut spans, 9, 0, 2)?;
  assert_next(&mut spans, 10, 0, 2)?;
  assert_finished(Some(&mut spans))?;

  let near = span_near_unordered_query_with_clauses(1, [near, span_term_query(FIELD, "u2")])?;
  let weight = near.create_weight(&test.searcher, &ScoreMode::CompleteNoScores, 1.0)?;
  let mut spans = weight
    .get_spans(&test.searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("expected spans");
  assert_next(&mut spans, 4, 0, 3)?;
  assert_next(&mut spans, 4, 1, 3)?; // Unordered spans can be subsets.
  assert_next(&mut spans, 5, 0, 4)?;
  assert_next(&mut spans, 5, 2, 4)?;
  assert_next(&mut spans, 8, 0, 4)?;
  assert_next(&mut spans, 8, 2, 4)?;
  assert_next(&mut spans, 9, 0, 2)?;
  assert_next(&mut spans, 9, 0, 4)?;
  assert_next(&mut spans, 10, 0, 2)?;
  assert_finished(Some(&mut spans))?;
  test.tear_down()
}

#[test]
fn test_span_or_empty() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  let mut spans = test.or_spans(&[])?;
  assert_finished(spans.as_mut())?;
  test.tear_down()
}

#[test]
fn test_span_or_single() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  let mut spans = test.or_spans(&["w5"])?.expect("expected spans");
  assert_next(&mut spans, 0, 4, 5)?;
  assert_finished(Some(&mut spans))?;
  test.tear_down()
}

#[test]
fn test_span_or_double() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  let mut spans = test.or_spans(&["w5", "yy"])?.expect("expected spans");
  assert_next(&mut spans, 0, 4, 5)?;
  assert_next(&mut spans, 2, 3, 4)?;
  assert_next(&mut spans, 3, 4, 5)?;
  assert_next(&mut spans, 7, 3, 4)?;
  assert_finished(Some(&mut spans))?;
  test.tear_down()
}

#[test]
fn test_span_or_double_advance() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  let mut spans = test.or_spans(&["w5", "yy"])?.expect("expected spans");
  assert_eq!(3, spans.advance(3)?, "initial advance");
  assert_next(&mut spans, 3, 4, 5)?;
  assert_next(&mut spans, 7, 3, 4)?;
  assert_finished(Some(&mut spans))?;
  test.tear_down()
}

#[test]
fn test_span_or_unused() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  let mut spans = test
    .or_spans(&["w5", "unusedTerm", "yy"])?
    .expect("expected spans");
  assert_next(&mut spans, 0, 4, 5)?;
  assert_next(&mut spans, 2, 3, 4)?;
  assert_next(&mut spans, 3, 4, 5)?;
  assert_next(&mut spans, 7, 3, 4)?;
  assert_finished(Some(&mut spans))?;
  test.tear_down()
}

#[test]
fn test_span_or_triple_same_doc() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  let mut spans = test.or_spans(&["t1", "t2", "t3"])?.expect("expected spans");
  assert_next(&mut spans, 11, 0, 1)?;
  assert_next(&mut spans, 11, 1, 2)?;
  assert_next(&mut spans, 11, 2, 3)?;
  assert_next(&mut spans, 11, 3, 4)?;
  assert_next(&mut spans, 11, 4, 5)?;
  assert_next(&mut spans, 11, 5, 6)?;
  assert_finished(Some(&mut spans))?;
  test.tear_down()
}

// LUCENE-1404
fn add_doc<R: Rng + ?Sized>(
  random: &mut R,
  writer: &IndexWriter<DirEnum>,
  field_to_type: &mut HashMap<String, FieldType>,
  id: &str,
  text: &str,
) -> Result<()> {
  let mut doc = Document::new();
  doc.add(new_string_field(
    random,
    "id",
    id,
    Store::Yes,
    field_to_type,
  )?);
  doc.add(new_text_field(
    random,
    "text",
    text,
    Store::Yes,
    field_to_type,
  )?);
  writer.add_document(doc)?;
  Ok(())
}

// LUCENE-1404
fn hit_count(searcher: &DefaultIndexSearchCR, word: &str) -> Result<i32> {
  searcher.count(TermQuery::new(Term::from_text("text", word)))
}

// LUCENE-1404
fn create_span(value: &str) -> SpanQueryEnum {
  span_term_query("text", value)
}

// LUCENE-1404
fn create_span_near(
  slop: i32,
  ordered: bool,
  clauses: [SpanQueryEnum; 2],
) -> Result<SpanQueryEnum> {
  if ordered {
    span_near_ordered_query_with_clauses(slop, clauses)
  } else {
    span_near_unordered_query_with_clauses(slop, clauses)
  }
}

// LUCENE-1404
fn create_span_near_from_terms(
  slop: i32,
  ordered: bool,
  term1: &str,
  term2: &str,
) -> Result<SpanQueryEnum> {
  create_span_near(slop, ordered, [create_span(term1), create_span(term2)])
}

// LUCENE-1404
#[test]
fn test_npe_span_query() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;
  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::with_analyzer(analyzer)?)?;

  // Add documents.
  let mut field_to_type = HashMap::new();
  add_doc(
    &mut random,
    &writer,
    &mut field_to_type,
    "1",
    "the big dogs went running to the market",
  )?;
  add_doc(
    &mut random,
    &writer,
    &mut field_to_type,
    "2",
    "the cat chased the mouse, then the cat ate the mouse quickly",
  )?;

  // Commit.
  writer.close()?;

  // Get searcher.
  let reader = directory_reader::open(dir.clone())?;
  let searcher = new_searcher(&mut random, reader)?;

  // Control (make sure docs indexed).
  assert_eq!(2, hit_count(&searcher, "the")?);
  assert_eq!(1, hit_count(&searcher, "cat")?);
  assert_eq!(1, hit_count(&searcher, "dogs")?);
  assert_eq!(0, hit_count(&searcher, "rabbit")?);

  // Regression check. Nesting these span queries must succeed without errors.
  let inner = create_span_near_from_terms(4, false, "chased", "cat")?;
  let query = create_span_near(0, true, [inner, create_span("ate")])?;
  assert_eq!(1, searcher.search(query, 10)?.total_hits.value());
  searcher.get_index_reader().close()?;
  dir.close()?;
  test.tear_down()
}

#[test]
fn test_span_not_with_multiterm() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;

  let query = span_not_query_with_pre_post(
    span_term_query(FIELD, "r1"),
    SpanMultiTermQueryWrapper::new(PrefixQuery::new(Term::from_text(FIELD, "s1"))?).into(),
    3,
    3,
  )?;
  test.check_hits(&mut random, query.into(), &[14])?;

  let query = span_not_query_with_pre_post(
    span_term_query(FIELD, "r1"),
    SpanMultiTermQueryWrapper::new(FuzzyQuery::with_max_edits_and_prefix(
      Term::from_text(FIELD, "s12"),
      1,
      2,
    )?)
    .into(),
    3,
    3,
  )?;
  test.check_hits(&mut random, query.into(), &[14])?;

  let query = span_not_query_with_pre_post(
    SpanMultiTermQueryWrapper::new(PrefixQuery::new(Term::from_text(FIELD, "r"))?).into(),
    span_term_query(FIELD, "s21"),
    3,
    3,
  )?;
  test.check_hits(&mut random, query.into(), &[13])?;
  test.tear_down()
}

#[test]
fn test_span_nots() -> Result<()> {
  let mut random = random();
  let test = TestSpans::set_up(&mut random)?;

  assert_eq!(
    0,
    test.span_count("s2", 0, "s2", 0, 0)?,
    "SpanNotIncludeExcludeSame1",
  );
  assert_eq!(
    0,
    test.span_count("s2", 0, "s2", 10, 10)?,
    "SpanNotIncludeExcludeSame2",
  );

  // Focus on behind.
  assert_eq!(
    1,
    test.span_count("s2", 0, "s1", 6, 0)?,
    "SpanNotS2NotS1_6_0",
  );
  assert_eq!(
    2,
    test.span_count("s2", 0, "s1", 5, 0)?,
    "SpanNotS2NotS1_5_0",
  );
  assert_eq!(
    3,
    test.span_count("s2", 0, "s1", 3, 0)?,
    "SpanNotS2NotS1_3_0",
  );
  assert_eq!(
    4,
    test.span_count("s2", 0, "s1", 2, 0)?,
    "SpanNotS2NotS1_2_0",
  );
  assert_eq!(
    4,
    test.span_count("s2", 0, "s1", 0, 0)?,
    "SpanNotS2NotS1_0_0",
  );

  // Focus on both.
  assert_eq!(
    2,
    test.span_count("s2", 0, "s1", 3, 1)?,
    "SpanNotS2NotS1_3_1",
  );
  assert_eq!(
    3,
    test.span_count("s2", 0, "s1", 2, 1)?,
    "SpanNotS2NotS1_2_1",
  );
  assert_eq!(
    3,
    test.span_count("s2", 0, "s1", 1, 1)?,
    "SpanNotS2NotS1_1_1",
  );
  assert_eq!(
    0,
    test.span_count("s2", 0, "s1", 10, 10)?,
    "SpanNotS2NotS1_10_10",
  );

  // Focus on ahead.
  assert_eq!(
    0,
    test.span_count("s1", 0, "s2", 10, 10)?,
    "SpanNotS1NotS2_10_10",
  );
  assert_eq!(
    3,
    test.span_count("s1", 0, "s2", 0, 1)?,
    "SpanNotS1NotS2_0_1",
  );
  assert_eq!(
    3,
    test.span_count("s1", 0, "s2", 0, 2)?,
    "SpanNotS1NotS2_0_2",
  );
  assert_eq!(
    2,
    test.span_count("s1", 0, "s2", 0, 3)?,
    "SpanNotS1NotS2_0_3",
  );
  assert_eq!(
    1,
    test.span_count("s1", 0, "s2", 0, 4)?,
    "SpanNotS1NotS2_0_4",
  );
  assert_eq!(
    0,
    test.span_count("s1", 0, "s2", 0, 8)?,
    "SpanNotS1NotS2_0_8",
  );

  // Exclude does not exist.
  assert_eq!(
    3,
    test.span_count("s1", 0, "s3", 8, 8)?,
    "SpanNotS1NotS3_8_8",
  );

  // Include does not exist.
  assert_eq!(
    0,
    test.span_count("s3", 0, "s1", 8, 8)?,
    "SpanNotS3NotS1_8_8",
  );

  // Negative values.
  assert_eq!(
    1,
    test.span_count("s2 s1", 10, "xx", 0, 0)?,
    "SpanNotS2S1NotXXNeg_0_0",
  );
  assert_eq!(
    1,
    test.span_count("s2 s1", 10, "xx", -1, -1)?,
    "SpanNotS2S1NotXXNeg_1_1",
  );
  assert_eq!(
    2,
    test.span_count("s2 s1", 10, "xx", 0, -2)?,
    "SpanNotS2S1NotXXNeg_0_2",
  );
  assert_eq!(
    2,
    test.span_count("s2 s1", 10, "xx", -1, -2)?,
    "SpanNotS2S1NotXXNeg_1_2",
  );
  assert_eq!(
    2,
    test.span_count("s2 s1", 10, "xx", -2, -1)?,
    "SpanNotS2S1NotXXNeg_2_1",
  );
  assert_eq!(
    2,
    test.span_count("s2 s1", 10, "xx", -3, -1)?,
    "SpanNotS2S1NotXXNeg_3_1",
  );
  assert_eq!(
    2,
    test.span_count("s2 s1", 10, "xx", -1, -3)?,
    "SpanNotS2S1NotXXNeg_1_3",
  );
  assert_eq!(
    3,
    test.span_count("s2 s1", 10, "xx", -2, -2)?,
    "SpanNotS2S1NotXXNeg_2_2",
  );

  test.tear_down()
}
