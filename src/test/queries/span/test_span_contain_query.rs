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
  assert_finished, assert_next, span_containing_query, span_near_ordered_query, span_or_query,
  span_term_query, span_within_query,
};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::leaf_reader::LRPosting;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::query::Query;
use crate::core::search::score_mode::ScoreMode;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_query::{SpanQueryEnum, SpanQuerySpans};
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::lucene_test_case::{
  get_only_leaf_reader, new_directory_shared, new_index_writer_config_with_analyzer,
  new_log_merge_policy, new_searcher, new_text_field, random,
};
use crate::test_framework::core::util::{DefaultCRReader, DefaultIndexSearchLR, DefaultLRReader};
use std::collections::HashMap;
use std::sync::Arc;

struct TestSpanContainQuery {
  searcher: DefaultIndexSearchLR,
  reader: DefaultCRReader,
  directory: Arc<DirEnum>,
}

const FIELD: &str = "field";
type TestSpans = SpanQuerySpans<LRPosting<DefaultLRReader>>;

impl TestSpanContainQuery {
  fn set_up() -> Result<Self> {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let analyzer = MockAnalyzer::new(&mut random);
    let mut config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);

    let mut field_to_type = HashMap::new();
    for value in Self::DOC_FIELDS {
      let mut doc = Document::new();
      doc.add(new_text_field(
        &mut random,
        FIELD,
        value,
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document(&mut random, doc)?;
    }
    writer.force_merge(&mut random, 1)?;
    let reader = writer.get_reader(&mut random)?;
    writer.close(&mut random)?;
    let searcher = new_searcher(&mut random, get_only_leaf_reader(&reader)?)?;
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

  const DOC_FIELDS: [&str; 4] = [
    "w1 w2 w3 w4 w5",
    "w1 w3 w2 w3",
    "w1 xx w2 yy w3",
    "w1 w3 xx w2 yy w3",
  ];

  #[allow(dead_code)] // Kept in the same place as the Java fixture helper.
  fn check_hits(&self, query: Query, results: &[i32]) -> Result<()> {
    CheckHits::check_hits(&mut random(), query, FIELD, &self.searcher, results)
  }

  fn make_spans(&self, sq: SpanQueryEnum) -> Result<Option<TestSpans>> {
    sq.create_weight(&self.searcher, &ScoreMode::CompleteNoScores, 1.0)?
      .get_spans(&self.searcher.get_leaf_contexts()?[0], Postings::Positions)
  }

  fn tst_equal_spans(
    &self,
    mes: &str,
    expected_q: SpanQueryEnum,
    actual_q: SpanQueryEnum,
  ) -> Result<()> {
    let expected = self.make_spans(expected_q)?;
    let actual = self.make_spans(actual_q)?;
    Self::tst_equal_span_iterators(
      mes,
      expected.expect("expected comparison spans"),
      actual.expect("expected actual spans"),
    )
  }

  fn tst_equal_span_iterators(
    _mes: &str,
    mut expected: TestSpans,
    mut actual: TestSpans,
  ) -> Result<()> {
    while expected.next_doc()? != NO_MORE_DOCS {
      assert_eq!(expected.doc_id(), actual.next_doc()?);
      assert_eq!(expected.doc_id(), actual.doc_id());
      while expected.next_start_position()? != NO_MORE_POSITIONS {
        assert_eq!(expected.start_position(), actual.next_start_position()?);
        assert_eq!(expected.start_position(), actual.start_position(), "start");
        assert_eq!(expected.end_position(), actual.end_position(), "end");
      }
    }
    Ok(())
  }
}

#[test]
fn test_span_contain_term() -> Result<()> {
  let test = TestSpanContainQuery::set_up()?;
  let stq = span_term_query(FIELD, "w3");
  let containing_q = span_containing_query(stq.clone(), stq.clone())?;
  let contained_q = span_within_query(stq.clone(), stq.clone())?;
  test.tst_equal_spans("containing", stq.clone(), containing_q)?;
  test.tst_equal_spans("containing", stq, contained_q)?;
  test.tear_down()
}

#[test]
fn test_span_contain_phrase_both_words() -> Result<()> {
  let test = TestSpanContainQuery::set_up()?;
  let w2 = "w2";
  let w3 = "w3";
  let phrase_q = span_near_ordered_query(FIELD, 0, &[w2, w3])?;
  let w23 = span_or_query(FIELD, &[w2, w3])?;
  let containing_phrase_or = span_containing_query(phrase_q.clone(), w23.clone())?;
  let contained_phrase_or = span_within_query(phrase_q.clone(), w23)?;
  test.tst_equal_spans("containing phrase or", phrase_q, containing_phrase_or)?;
  let mut spans = test
    .make_spans(contained_phrase_or)?
    .expect("expected contained phrase spans");
  assert_next(&mut spans, 0, 1, 2)?;
  assert_next(&mut spans, 0, 2, 3)?;
  assert_next(&mut spans, 1, 2, 3)?;
  assert_next(&mut spans, 1, 3, 4)?;
  assert_finished(Some(&mut spans))?;
  drop(spans);
  test.tear_down()
}

#[test]
fn test_span_contain_phrase_first_word() -> Result<()> {
  let test = TestSpanContainQuery::set_up()?;
  let w2 = "w2";
  let w3 = "w3";
  let stqw2 = span_term_query(FIELD, w2);
  let phrase_q = span_near_ordered_query(FIELD, 0, &[w2, w3])?;
  let containing_phrase_w2 = span_containing_query(phrase_q.clone(), stqw2.clone())?;
  let contained_phrase_w2 = span_within_query(phrase_q.clone(), stqw2)?;
  test.tst_equal_spans("containing phrase w2", phrase_q, containing_phrase_w2)?;
  let mut spans = test
    .make_spans(contained_phrase_w2)?
    .expect("expected contained phrase spans");
  assert_next(&mut spans, 0, 1, 2)?;
  assert_next(&mut spans, 1, 2, 3)?;
  assert_finished(Some(&mut spans))?;
  drop(spans);
  test.tear_down()
}

#[test]
fn test_span_contain_phrase_second_word() -> Result<()> {
  let test = TestSpanContainQuery::set_up()?;
  let w2 = "w2";
  let w3 = "w3";
  let stqw3 = span_term_query(FIELD, w3);
  let phrase_q = span_near_ordered_query(FIELD, 0, &[w2, w3])?;
  let containing_phrase_w3 = span_containing_query(phrase_q.clone(), stqw3.clone())?;
  let contained_phrase_w3 = span_within_query(phrase_q.clone(), stqw3)?;
  test.tst_equal_spans("containing phrase w3", phrase_q, containing_phrase_w3)?;
  let mut spans = test
    .make_spans(contained_phrase_w3)?
    .expect("expected contained phrase spans");
  assert_next(&mut spans, 0, 2, 3)?;
  assert_next(&mut spans, 1, 3, 4)?;
  assert_finished(Some(&mut spans))?;
  drop(spans);
  test.tear_down()
}
