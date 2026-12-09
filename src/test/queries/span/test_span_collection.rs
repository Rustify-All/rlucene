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

use crate::core::document::document::Document;
use crate::core::document::field_type::FieldType;
use crate::core::document::text_field::TYPE_STORED;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::query::QueryBase;
use crate::core::search::score_mode::ScoreMode;
use crate::core::store::directory::{DirEnum, Directory};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_not_query::SpanNotQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::Spans;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  get_only_leaf_reader, new_directory_shared, new_field, new_index_writer_config_with_analyzer,
  new_log_merge_policy, new_searcher, random,
};
use crate::test_framework::core::util::{DefaultCRReader, DefaultIndexSearchLR};
use rand::Rng;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

struct TestSpanCollection {
  searcher: DefaultIndexSearchLR,
  directory: Arc<DirEnum>,
  reader: DefaultCRReader,
}

const FIELD: &str = "field";

static OFFSETS: LazyLock<FieldType> = LazyLock::new(|| {
  let mut field_type = FieldType::from_ref(&*TYPE_STORED).unwrap();
  field_type
    .set_index_options(IndexOptions::DocsAndFreqsAndPositionsAndOffsets)
    .unwrap();
  field_type
});

impl TestSpanCollection {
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

    // Reuse the same randomized field type for each document in this fixture.
    let mut field_to_type = HashMap::new();
    for value in DOC_FIELDS {
      let mut doc = Document::new();
      doc.add(new_field(
        random,
        FIELD,
        value,
        &OFFSETS,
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

#[derive(Default)]
struct TermCollector {
  terms: HashSet<Term>,
}

impl SpanCollector for TermCollector {
  fn collect_leaf<P: PostingsEnum>(
    &mut self,
    _postings: &mut P,
    _position: i32,
    term: &Term,
  ) -> Result<()> {
    self.terms.insert(term.clone());
    Ok(())
  }

  fn reset(&mut self) {
    self.terms.clear();
  }
}

const DOC_FIELDS: [&str; 4] = [
  "w1 w2 w3 w4 w5",
  "w1 w3 w2 w3 zz",
  "w1 xx w2 yy w4",
  "w1 w2 w1 w4 w2 w3",
];

fn check_collected_terms<S: Spans>(
  spans: &mut S,
  collector: &mut TermCollector,
  expected_terms: &[Term],
) -> Result<()> {
  collector.reset();
  spans.collect(collector)?;
  for term in expected_terms {
    assert!(collector.terms.contains(term), "Missing term {term}");
  }
  assert_eq!(
    expected_terms.len(),
    collector.terms.len(),
    "Unexpected terms found"
  );
  Ok(())
}

#[test]
fn test_nested_near_query() -> Result<()> {
  let mut random = random();
  let test = TestSpanCollection::set_up(&mut random)?;
  // Drop the spans before tear_down closes the reader and directory.
  {
    // near(w1, near(w2, or(w3, w4)))
    let q1 = SpanTermQuery::new(Term::from_text(FIELD, "w1"));
    let q2 = SpanTermQuery::new(Term::from_text(FIELD, "w2"));
    let q3 = SpanTermQuery::new(Term::from_text(FIELD, "w3"));
    let q4 = SpanTermQuery::new(Term::from_text(FIELD, "w4"));

    let q5 = SpanOrQuery::new([q4.into(), q3.into()])?;
    let q6 = SpanNearQuery::new([q2.into(), q5.into()], 1, true)?;
    let q7 = SpanNearQuery::new([q1.into(), q6.into()], 1, true)?;

    let mut collector = TermCollector::default();
    let searcher = &test.searcher;
    let weight = q7.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");
    assert_eq!(0, spans.advance(0)?);
    spans.next_start_position()?;
    check_collected_terms(
      &mut spans,
      &mut collector,
      &[
        Term::from_text(FIELD, "w1"),
        Term::from_text(FIELD, "w2"),
        Term::from_text(FIELD, "w3"),
      ],
    )?;

    assert_eq!(3, spans.advance(3)?);
    spans.next_start_position()?;
    check_collected_terms(
      &mut spans,
      &mut collector,
      &[
        Term::from_text(FIELD, "w1"),
        Term::from_text(FIELD, "w2"),
        Term::from_text(FIELD, "w4"),
      ],
    )?;
    spans.next_start_position()?;
    check_collected_terms(
      &mut spans,
      &mut collector,
      &[
        Term::from_text(FIELD, "w1"),
        Term::from_text(FIELD, "w2"),
        Term::from_text(FIELD, "w3"),
      ],
    )?;
  }
  test.tear_down()
}

#[test]
fn test_or_query() -> Result<()> {
  let mut random = random();
  let test = TestSpanCollection::set_up(&mut random)?;
  // Drop the spans before tear_down closes the reader and directory.
  {
    let searcher = &test.searcher;
    let q2 = SpanTermQuery::new(Term::from_text(FIELD, "w2"));
    let q3 = SpanTermQuery::new(Term::from_text(FIELD, "w3"));
    let or_query = SpanOrQuery::new([q2.into(), q3.into()])?;

    let mut collector = TermCollector::default();
    let weight = or_query.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");

    assert_eq!(1, spans.advance(1)?);
    spans.next_start_position()?;
    check_collected_terms(&mut spans, &mut collector, &[Term::from_text(FIELD, "w3")])?;
    spans.next_start_position()?;
    check_collected_terms(&mut spans, &mut collector, &[Term::from_text(FIELD, "w2")])?;
    spans.next_start_position()?;
    check_collected_terms(&mut spans, &mut collector, &[Term::from_text(FIELD, "w3")])?;

    assert_eq!(3, spans.advance(3)?);
    spans.next_start_position()?;
    check_collected_terms(&mut spans, &mut collector, &[Term::from_text(FIELD, "w2")])?;
    spans.next_start_position()?;
    check_collected_terms(&mut spans, &mut collector, &[Term::from_text(FIELD, "w2")])?;
    spans.next_start_position()?;
    check_collected_terms(&mut spans, &mut collector, &[Term::from_text(FIELD, "w3")])?;
  }
  test.tear_down()
}

#[test]
fn test_span_not_query() -> Result<()> {
  let mut random = random();
  let test = TestSpanCollection::set_up(&mut random)?;
  // Drop the spans before tear_down closes the reader and directory.
  {
    let q1 = SpanTermQuery::new(Term::from_text(FIELD, "w1"));
    let q2 = SpanTermQuery::new(Term::from_text(FIELD, "w2"));
    let q3 = SpanTermQuery::new(Term::from_text(FIELD, "w3"));

    let near_query = SpanNearQuery::new([q1.into(), q2.into()], 2, true)?;
    let not_query = SpanNotQuery::new(near_query.into(), q3.into())?;

    let mut collector = TermCollector::default();
    let searcher = &test.searcher;
    let weight = not_query.create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let mut spans = weight
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
      .expect("expected spans");

    assert_eq!(2, spans.advance(2)?);
    spans.next_start_position()?;
    check_collected_terms(
      &mut spans,
      &mut collector,
      &[Term::from_text(FIELD, "w1"), Term::from_text(FIELD, "w2")],
    )?;
  }
  test.tear_down()
}
