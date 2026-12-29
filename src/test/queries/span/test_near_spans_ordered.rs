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

use super::span_test_util::{assert_finished, assert_next};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::term::Term;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::query::QueryBase;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::weight::Weight;
use crate::core::store::directory::{DirEnum, Directory};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::Spans;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::lucene_test_case::{
  get_only_leaf_reader, new_directory_shared, new_index_writer_config_with_analyzer,
  new_log_merge_policy, new_searcher, new_text_field, random,
};
use crate::test_framework::core::util::{DefaultCRReader, DefaultIndexSearchLR};
use rand::Rng;
use std::collections::HashMap;
use std::sync::Arc;

struct TestNearSpansOrdered {
  searcher: DefaultIndexSearchLR,
  directory: Arc<DirEnum>,
  reader: DefaultCRReader,
}

const FIELD: &str = "field";

impl TestNearSpansOrdered {
  fn tear_down(&self) -> Result<()> {
    self.reader.close()?;
    self.directory.close()
  }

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
        Store::No,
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
      directory,
      reader,
    })
  }
}

// The commented fixture at the end of Lucene's test repeats these seven
// documents in this order. Document 6 is the "go to webpage" hit.
const DOC_FIELDS: [&str; 7] = [
  "w1 w2 w3 w4 w5",
  "w1 w3 w2 w3 zz",
  "w1 xx w2 yy w3",
  "w1 w3 xx w2 yy w3 zz",
  "t1 t2 t2 t1",
  "g x x g g x x x g g x x g",
  "go to webpage",
];

fn make_query_with_terms(
  s1: &str,
  s2: &str,
  s3: &str,
  slop: i32,
  in_order: bool,
) -> Result<SpanNearQuery> {
  SpanNearQuery::new(
    [
      SpanTermQuery::new(Term::from_text(FIELD, s1)).into(),
      SpanTermQuery::new(Term::from_text(FIELD, s2)).into(),
      SpanTermQuery::new(Term::from_text(FIELD, s3)).into(),
    ],
    slop,
    in_order,
  )
}

fn make_query() -> Result<SpanNearQuery> {
  make_query_with_terms("w1", "w2", "w3", 1, true)
}

fn make_overlapped_query(
  sqt1: &str,
  sqt2: &str,
  sq_ordered: bool,
  t3: &str,
  ordered: bool,
) -> Result<SpanNearQuery> {
  SpanNearQuery::new(
    [
      SpanNearQuery::new(
        [
          SpanTermQuery::new(Term::from_text(FIELD, sqt1)).into(),
          SpanTermQuery::new(Term::from_text(FIELD, sqt2)).into(),
        ],
        1,
        sq_ordered,
      )?
      .into(),
      SpanTermQuery::new(Term::from_text(FIELD, t3)).into(),
    ],
    0,
    ordered,
  )
}

#[test]
fn test_span_near_query() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    CheckHits::check_hits(&mut random, q.into(), FIELD, searcher, &[0, 1])?;
  }
  test.tear_down()
}

fn s<S: Spans>(span: &S) -> String {
  s_from_positions(span.doc_id(), span.start_position(), span.end_position())
}

fn s_from_positions(doc: i32, start: i32, end: i32) -> String {
  format!("s({doc},{start},{end})")
}

#[test]
fn test_near_spans_next() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut span = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_next(&mut span, 0, 0, 3)?;
    assert_next(&mut span, 1, 0, 4)?;
    assert_finished(Some(&mut span))?;
  }
  test.tear_down()
}

/// For this query each matching document has a single span, so advancing
/// to `doc + 1` visits the same spans as iterating through positions.
/// Advancing that way can skip matches in documents with multiple spans.
#[test]
fn test_near_spans_advance_like_next() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut span = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_eq!(0, span.advance(0)?);
    assert_eq!(0, span.next_start_position()?);
    assert_eq!(s_from_positions(0, 0, 3), s(&span));
    assert_eq!(1, span.advance(1)?);
    assert_eq!(0, span.next_start_position()?);
    assert_eq!(s_from_positions(1, 0, 4), s(&span));
    assert_eq!(NO_MORE_DOCS, span.advance(2)?);
  }
  test.tear_down()
}

#[test]
fn test_near_spans_next_then_advance() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut span = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_ne!(NO_MORE_DOCS, span.next_doc()?);
    assert_eq!(0, span.next_start_position()?);
    assert_eq!(s_from_positions(0, 0, 3), s(&span));
    assert_ne!(NO_MORE_DOCS, span.advance(1)?);
    assert_eq!(0, span.next_start_position()?);
    assert_eq!(s_from_positions(1, 0, 4), s(&span));
    assert_eq!(NO_MORE_DOCS, span.next_doc()?);
  }
  test.tear_down()
}

#[test]
fn test_near_spans_next_then_advance_past() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut span = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_ne!(NO_MORE_DOCS, span.next_doc()?);
    assert_eq!(0, span.next_start_position()?);
    assert_eq!(s_from_positions(0, 0, 3), s(&span));
    assert_eq!(NO_MORE_DOCS, span.advance(2)?);
  }
  test.tear_down()
}

#[test]
fn test_near_spans_advance_past() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut span = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_eq!(NO_MORE_DOCS, span.advance(2)?);
  }
  test.tear_down()
}

#[test]
fn test_near_spans_advance_to_0() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut span = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_eq!(0, span.advance(0)?);
    assert_eq!(0, span.next_start_position()?);
    assert_eq!(s_from_positions(0, 0, 3), s(&span));
  }
  test.tear_down()
}

#[test]
fn test_near_spans_advance_to_1() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut span = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_eq!(1, span.advance(1)?);
    assert_eq!(0, span.next_start_position()?);
    assert_eq!(s_from_positions(1, 0, 4), s(&span));
  }
  test.tear_down()
}

/// Reproduces the NearSpans regression through scorer advancement.
#[test]
fn test_span_near_scorer_skip_to_1() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let weight = searcher.create_weight(searcher.rewrite(q)?, ScoreMode::Complete, 1.0)?;
    let top_reader_context = searcher.get_top_reader_context();
    let leaf = &top_reader_context.leaves()?[0];
    let mut scorer = weight.scorer(leaf, searcher)?.expect("expected scorer");
    assert_eq!(1, scorer.advance(1)?);
  }
  test.tear_down()
}

#[test]
fn test_overlapped_ordered_span() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_overlapped_query("w5", "w3", false, "w4", true)?;
    CheckHits::check_hits(&mut random, q.into(), FIELD, searcher, &[])?;
  }
  test.tear_down()
}

#[test]
fn test_overlapped_non_ordered_span() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_overlapped_query("w3", "w5", true, "w4", false)?;
    CheckHits::check_hits(&mut random, q.into(), FIELD, searcher, &[0])?;
  }
  test.tear_down()
}

#[test]
fn test_non_overlapped_ordered_span() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_overlapped_query("w3", "w4", true, "w5", true)?;
    CheckHits::check_hits(&mut random, q.into(), FIELD, searcher, &[0])?;
  }
  test.tear_down()
}

#[test]
fn test_ordered_span_iteration() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = SpanNearQuery::new(
      [
        SpanOrQuery::new([
          SpanTermQuery::new(Term::from_text(FIELD, "w1")).into(),
          SpanTermQuery::new(Term::from_text(FIELD, "w2")).into(),
        ])?
        .into(),
        SpanTermQuery::new(Term::from_text(FIELD, "w4")).into(),
      ],
      10,
      true,
    )?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_next(&mut spans, 0, 0, 4)?;
    assert_next(&mut spans, 0, 1, 4)?;
    assert_finished(Some(&mut spans))?;
  }
  test.tear_down()
}

#[test]
fn test_ordered_span_iteration_same_terms_1() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD, "t1")).into(),
        SpanTermQuery::new(Term::from_text(FIELD, "t2")).into(),
      ],
      1,
      true,
    )?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_next(&mut spans, 4, 0, 2)?;
    assert_finished(Some(&mut spans))?;
  }
  test.tear_down()
}

#[test]
fn test_ordered_span_iteration_same_terms_2() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD, "t2")).into(),
        SpanTermQuery::new(Term::from_text(FIELD, "t1")).into(),
      ],
      1,
      true,
    )?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_next(&mut spans, 4, 1, 4)?;
    assert_next(&mut spans, 4, 2, 4)?;
    assert_finished(Some(&mut spans))?;
  }
  test.tear_down()
}

/// Reproduces the NearSpans regression through the scorer's explanation.
#[test]
fn test_span_near_scorer_explain() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = make_query()?;
    let explanation = searcher.explain(q, 1)?;
    assert!(
      0.0
        <= explanation
          .get_value()
          .to_f64()
          .expect("expected numeric score"),
      "Scorer explanation value for doc#1 isn't positive: {explanation}",
    );
  }
  test.tear_down()
}

#[test]
fn test_gaps() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let mut q = SpanNearQuery::new_ordered_near_query(FIELD)
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "w1")).into())?
      .add_gap(1)?
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "w2")).into())?
      .build()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_next(&mut spans, 1, 0, 3)?;
    assert_next(&mut spans, 2, 0, 3)?;
    assert_finished(Some(&mut spans))?;

    q = SpanNearQuery::new_ordered_near_query(FIELD)
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "w1")).into())?
      .add_gap(1)?
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "w2")).into())?
      .add_gap(1)?
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "w3")).into())?
      .set_slop(1)
      .build()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_next(&mut spans, 2, 0, 5)?;
    assert_next(&mut spans, 3, 0, 6)?;
    assert_finished(Some(&mut spans))?;
  }
  test.tear_down()
}

#[test]
fn test_multiple_gaps() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = SpanNearQuery::new_ordered_near_query(FIELD)
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "g")).into())?
      .add_gap(2)?
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "g")).into())?
      .build()?;
    let weight = q.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_next(&mut spans, 5, 0, 4)?;
    assert_next(&mut spans, 5, 9, 13)?;
    assert_finished(Some(&mut spans))?;
  }
  test.tear_down()
}

#[test]
fn test_nested_gaps() -> Result<()> {
  let mut random = random();
  let test = TestNearSpansOrdered::set_up(&mut random)?;
  {
    let searcher = &test.searcher;
    let q = SpanNearQuery::new_ordered_near_query(FIELD)
      .add_clause(
        SpanOrQuery::new([
          SpanTermQuery::new(Term::from_text(FIELD, "open")).into(),
          SpanNearQuery::new_ordered_near_query(FIELD)
            .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "go")).into())?
            .add_gap(1)?
            .build()?
            .into(),
        ])?
        .into(),
      )?
      .add_clause(SpanTermQuery::new(Term::from_text(FIELD, "webpage")).into())?
      .build()?;

    let top_docs = searcher.search(q, 1)?;
    assert_eq!(6, top_docs.score_docs[0].doc);
  }
  test.tear_down()
}
