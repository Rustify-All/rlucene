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
use crate::core::document::field::{Field, Store};
use crate::core::document::field_type::FieldType;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_visitor::term_collector;
use crate::core::search::regexp_query::RegexpQuery;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::field_masking_span_query::FieldMaskingSpanQuery;
use crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::search::similarity::search_similarity;
use crate::test_framework::core::util::lucene_test_case::{
  get_only_leaf_reader, new_directory_shared, new_index_writer_config_with_analyzer,
  new_log_merge_policy, new_searcher_with_reader, new_searcher_with_reader_and_similarity,
  new_text_field, random,
};
use crate::test_framework::core::util::{DefaultCRReader, DefaultIndexSearchLR, DefaultLRReader};
use rand::Rng;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

fn doc<const N: usize>(fields: [Field; N]) -> Document {
  let mut doc = Document::new();
  for field in fields {
    doc.add(field);
  }
  doc
}

fn field<R: Rng + ?Sized>(
  random: &mut R,
  name: &str,
  value: &str,
  field_to_type: &mut HashMap<String, FieldType>,
) -> Result<Field> {
  new_text_field(random, name, value, Store::No, field_to_type)
}

struct TestFieldMaskingSpanQuery<SIM: Similarity> {
  searcher: DefaultIndexSearchLR<SIM>,
  directory: Arc<DirEnum>,
  reader: DefaultCRReader,
}

impl<SIM: Similarity> TestFieldMaskingSpanQuery<SIM> {
  fn before_class<F>(new_searcher: F) -> Result<Self>
  where
    F: FnOnce(DefaultLRReader) -> Result<DefaultIndexSearchLR<SIM>>,
  {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let analyzer = MockAnalyzer::new(&mut random);
    let mut config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);
    let mut field_to_type = HashMap::new();

    let document = doc([
      field(&mut random, "id", "0", &mut field_to_type)?,
      field(&mut random, "gender", "male", &mut field_to_type)?,
      field(&mut random, "first", "james", &mut field_to_type)?,
      field(&mut random, "last", "jones", &mut field_to_type)?,
    ]);
    writer.add_document(&mut random, document)?;

    let document = doc([
      field(&mut random, "id", "1", &mut field_to_type)?,
      field(&mut random, "gender", "male", &mut field_to_type)?,
      field(&mut random, "first", "james", &mut field_to_type)?,
      field(&mut random, "last", "smith", &mut field_to_type)?,
      field(&mut random, "gender", "female", &mut field_to_type)?,
      field(&mut random, "first", "sally", &mut field_to_type)?,
      field(&mut random, "last", "jones", &mut field_to_type)?,
    ]);
    writer.add_document(&mut random, document)?;

    let document = doc([
      field(&mut random, "id", "2", &mut field_to_type)?,
      field(&mut random, "gender", "female", &mut field_to_type)?,
      field(&mut random, "first", "greta", &mut field_to_type)?,
      field(&mut random, "last", "jones", &mut field_to_type)?,
      field(&mut random, "gender", "female", &mut field_to_type)?,
      field(&mut random, "first", "sally", &mut field_to_type)?,
      field(&mut random, "last", "smith", &mut field_to_type)?,
      field(&mut random, "gender", "male", &mut field_to_type)?,
      field(&mut random, "first", "james", &mut field_to_type)?,
      field(&mut random, "last", "jones", &mut field_to_type)?,
    ]);
    writer.add_document(&mut random, document)?;

    let document = doc([
      field(&mut random, "id", "3", &mut field_to_type)?,
      field(&mut random, "gender", "female", &mut field_to_type)?,
      field(&mut random, "first", "lisa", &mut field_to_type)?,
      field(&mut random, "last", "jones", &mut field_to_type)?,
      field(&mut random, "gender", "male", &mut field_to_type)?,
      field(&mut random, "first", "bob", &mut field_to_type)?,
      field(&mut random, "last", "costas", &mut field_to_type)?,
    ]);
    writer.add_document(&mut random, document)?;

    let document = doc([
      field(&mut random, "id", "4", &mut field_to_type)?,
      field(&mut random, "gender", "female", &mut field_to_type)?,
      field(&mut random, "first", "sally", &mut field_to_type)?,
      field(&mut random, "last", "smith", &mut field_to_type)?,
      field(&mut random, "gender", "female", &mut field_to_type)?,
      field(&mut random, "first", "linda", &mut field_to_type)?,
      field(&mut random, "last", "dixit", &mut field_to_type)?,
      field(&mut random, "gender", "male", &mut field_to_type)?,
      field(&mut random, "first", "bubba", &mut field_to_type)?,
      field(&mut random, "last", "jones", &mut field_to_type)?,
    ]);
    writer.add_document(&mut random, document)?;

    writer.force_merge(&mut random, 1)?;
    let reader = writer.get_reader(&mut random)?;
    writer.close(&mut random)?;
    let searcher = new_searcher(get_only_leaf_reader(&reader)?)?;
    Ok(Self {
      searcher,
      directory,
      reader,
    })
  }

  fn after_class(self) -> Result<()> {
    let Self {
      searcher,
      reader,
      directory,
    } = self;
    drop(searcher);
    reader.close()?;
    drop(reader);
    directory.close()
  }

  fn check(&self, q: SpanQueryEnum, docs: &[i32]) -> Result<()> {
    CheckHits::check_hit_collector(&mut random(), q.into(), "", &self.searcher, docs)
  }
}

#[test]
fn test_rewrite0() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  let q: Query = FieldMaskingSpanQuery::new(
    SpanTermQuery::new(Term::from_text("last", "sally")).into(),
    "first",
  )
  .into();
  let qr = test.searcher.rewrite(q.clone())?;

  QueryUtils::check_equal(&q, &qr);

  let mut terms = HashSet::new();
  qr.visit(&mut term_collector(&mut terms))?;
  assert_eq!(1, terms.len());
  test.after_class()
}

#[test]
fn test_rewrite1() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  // Mask a query that rewrites to the two terms in the first field.
  // A multi-term span clause exercises that rewrite through the query enum.
  let rewriting_query =
    SpanMultiTermQueryWrapper::new(RegexpQuery::new(Term::from_text("first", "sally|james"))?);
  let q: Query = FieldMaskingSpanQuery::new(rewriting_query.into(), "first").into();
  let qr = test.searcher.rewrite(q.clone())?;

  QueryUtils::check_unequal(&q, &qr);

  let mut terms = HashSet::new();
  qr.visit(&mut term_collector(&mut terms))?;
  assert_eq!(2, terms.len());
  test.after_class()
}

#[test]
fn test_rewrite2() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  let q1 = SpanTermQuery::new(Term::from_text("last", "smith"));
  let q2 = SpanTermQuery::new(Term::from_text("last", "jones"));
  let q: Query = SpanNearQuery::new(
    [
      q1.into(),
      FieldMaskingSpanQuery::new(q2.into(), "last").into(),
    ],
    1,
    true,
  )?
  .into();
  let qr = test.searcher.rewrite(q.clone())?;

  QueryUtils::check_equal(&q, &qr);

  let mut terms = HashSet::new();
  qr.visit(&mut term_collector(&mut terms))?;
  assert_eq!(2, terms.len());
  test.after_class()
}

#[test]
fn test_equality1() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  let q1 = FieldMaskingSpanQuery::new(
    SpanTermQuery::new(Term::from_text("last", "sally")).into(),
    "first",
  );
  let q2 = FieldMaskingSpanQuery::new(
    SpanTermQuery::new(Term::from_text("last", "sally")).into(),
    "first",
  );
  let q3 = FieldMaskingSpanQuery::new(
    SpanTermQuery::new(Term::from_text("last", "sally")).into(),
    "XXXXX",
  );
  let q4 = FieldMaskingSpanQuery::new(
    SpanTermQuery::new(Term::from_text("last", "XXXXX")).into(),
    "first",
  );
  let q5 = FieldMaskingSpanQuery::new(
    SpanTermQuery::new(Term::from_text("xXXX", "sally")).into(),
    "first",
  );
  QueryUtils::check_equal(&q1, &q2);
  QueryUtils::check_unequal(&q1, &q3);
  QueryUtils::check_unequal(&q1, &q4);
  QueryUtils::check_unequal(&q1, &q5);
  test.after_class()
}

#[test]
fn test_noop0() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  let q1 = SpanTermQuery::new(Term::from_text("last", "sally"));
  let q = FieldMaskingSpanQuery::new(q1.into(), "first");
  // Expect no hits. Masking the field leaves the lookup for "sally" in "last".
  test.check(q.into(), &[])?;
  test.after_class()
}

#[test]
fn test_noop1() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  let q1 = SpanTermQuery::new(Term::from_text("last", "smith"));
  let q2 = SpanTermQuery::new(Term::from_text("last", "jones"));
  let q = SpanNearQuery::new(
    [
      q1.clone().into(),
      FieldMaskingSpanQuery::new(q2.clone().into(), "last").into(),
    ],
    0,
    true,
  )?;
  test.check(q.into(), &[1, 2])?;
  let q = SpanNearQuery::new(
    [
      FieldMaskingSpanQuery::new(q1.into(), "last").into(),
      FieldMaskingSpanQuery::new(q2.into(), "last").into(),
    ],
    0,
    true,
  )?;
  test.check(q.into(), &[1, 2])?;
  test.after_class()
}

#[test]
fn test_simple1() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  let q1 = SpanTermQuery::new(Term::from_text("first", "james"));
  let q2 = SpanTermQuery::new(Term::from_text("last", "jones"));
  let q = SpanNearQuery::new(
    [
      q1.clone().into(),
      FieldMaskingSpanQuery::new(q2.clone().into(), "first").into(),
    ],
    -1,
    false,
  )?;
  test.check(q.into(), &[0, 2])?;
  let q = SpanNearQuery::new(
    [
      FieldMaskingSpanQuery::new(q2.clone().into(), "first").into(),
      q1.clone().into(),
    ],
    -1,
    false,
  )?;
  test.check(q.into(), &[0, 2])?;
  let q = SpanNearQuery::new(
    [
      q2.clone().into(),
      FieldMaskingSpanQuery::new(q1.clone().into(), "last").into(),
    ],
    -1,
    false,
  )?;
  test.check(q.into(), &[0, 2])?;
  let q = SpanNearQuery::new(
    [
      FieldMaskingSpanQuery::new(q1.into(), "last").into(),
      q2.into(),
    ],
    -1,
    false,
  )?;
  test.check(q.into(), &[0, 2])?;
  test.after_class()
}

#[test]
#[ignore = "LUCENE-3723: the Java test requires TFIDF similarity"]
fn test_simple2() -> Result<()> {
  // When running with --ignored, supply the TF-IDF similarity this test assumes.
  let test = TestFieldMaskingSpanQuery::before_class(|reader| {
    new_searcher_with_reader_and_similarity(reader, search_similarity(classic_similarity::new()))
  })?;
  let q1 = SpanTermQuery::new(Term::from_text("gender", "female"));
  let q2 = SpanTermQuery::new(Term::from_text("last", "smith"));
  let q = SpanNearQuery::new(
    [
      q1.clone().into(),
      FieldMaskingSpanQuery::new(q2.clone().into(), "gender").into(),
    ],
    -1,
    false,
  )?;
  test.check(q.into(), &[2, 4])?;
  let q = SpanNearQuery::new(
    [
      FieldMaskingSpanQuery::new(q1.into(), "id").into(),
      FieldMaskingSpanQuery::new(q2.into(), "id").into(),
    ],
    -1,
    false,
  )?;
  test.check(q.into(), &[2, 4])?;
  test.after_class()
}

#[test]
fn test_spans0() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  let q1 = SpanTermQuery::new(Term::from_text("gender", "female"));
  let q2 = SpanTermQuery::new(Term::from_text("first", "james"));
  let q: SpanQueryEnum = SpanOrQuery::new([
    q1.into(),
    FieldMaskingSpanQuery::new(q2.into(), "gender").into(),
  ])?
  .into();
  test.check(q.clone(), &[0, 1, 2, 3, 4])?;

  let mut span = q
    .create_weight(&test.searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&test.searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("expected spans from the masked SpanOrQuery");
  assert_next(&mut span, 0, 0, 1)?;
  assert_next(&mut span, 1, 0, 1)?;
  assert_next(&mut span, 1, 1, 2)?;
  assert_next(&mut span, 2, 0, 1)?;
  assert_next(&mut span, 2, 1, 2)?;
  assert_next(&mut span, 2, 2, 3)?;
  assert_next(&mut span, 3, 0, 1)?;
  assert_next(&mut span, 4, 0, 1)?;
  assert_next(&mut span, 4, 1, 2)?;
  assert_finished(Some(&mut span))?;
  drop(span);
  test.after_class()
}

#[test]
fn test_spans1() -> Result<()> {
  let test = TestFieldMaskingSpanQuery::before_class(new_searcher_with_reader)?;
  let q1 = SpanTermQuery::new(Term::from_text("first", "sally"));
  let q2 = SpanTermQuery::new(Term::from_text("first", "james"));
  let q_a: SpanQueryEnum = SpanOrQuery::new([q1.into(), q2.into()])?.into();
  let q_b: SpanQueryEnum = FieldMaskingSpanQuery::new(q_a.clone(), "id").into();

  test.check(q_a.clone(), &[0, 1, 2, 4])?;
  test.check(q_b.clone(), &[0, 1, 2, 4])?;

  let mut span_a = q_a
    .create_weight(&test.searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&test.searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("expected spans from the SpanOrQuery");
  let mut span_b = q_b
    .create_weight(&test.searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&test.searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("expected spans from the field-masked SpanOrQuery");

  while span_a.next_doc()? != NO_MORE_DOCS {
    assert_ne!(NO_MORE_DOCS, span_b.next_doc()?, "spanB not still going");
    while span_a.next_start_position()? != NO_MORE_POSITIONS {
      assert_eq!(
        span_a.start_position(),
        span_b.next_start_position()?,
        "spanB start position"
      );
      assert_eq!(
        span_a.end_position(),
        span_b.end_position(),
        "spanB end position"
      );
    }
    assert_eq!(
      NO_MORE_POSITIONS,
      span_b.next_start_position()?,
      "spanB start position"
    );
  }
  assert_eq!(NO_MORE_DOCS, span_b.next_doc()?, "spanB end doc");
  drop(span_b);
  drop(span_a);
  test.after_class()
}

#[test]
#[ignore = "LUCENE-3723: the Java test requires TFIDF similarity"]
fn test_spans2() -> Result<()> {
  // When running with --ignored, supply the TF-IDF similarity this test assumes.
  let test = TestFieldMaskingSpanQuery::before_class(|reader| {
    new_searcher_with_reader_and_similarity(reader, search_similarity(classic_similarity::new()))
  })?;
  let q_a1 = SpanTermQuery::new(Term::from_text("gender", "female"));
  let q_a2 = SpanTermQuery::new(Term::from_text("first", "james"));
  let q_a = SpanOrQuery::new([
    q_a1.into(),
    FieldMaskingSpanQuery::new(q_a2.into(), "gender").into(),
  ])?;
  let q_b = SpanTermQuery::new(Term::from_text("last", "jones"));
  let q: SpanQueryEnum = SpanNearQuery::new(
    [
      FieldMaskingSpanQuery::new(q_a.into(), "id").into(),
      FieldMaskingSpanQuery::new(q_b.into(), "id").into(),
    ],
    -1,
    false,
  )?
  .into();
  test.check(q.clone(), &[0, 1, 2, 3])?;

  let mut span = q
    .create_weight(&test.searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&test.searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("expected spans from the nested field masks");
  assert_next(&mut span, 0, 0, 1)?;
  assert_next(&mut span, 1, 1, 2)?;
  assert_next(&mut span, 2, 0, 1)?;
  assert_next(&mut span, 2, 2, 3)?;
  assert_next(&mut span, 3, 0, 1)?;
  assert_finished(Some(&mut span))?;
  drop(span);
  test.after_class()
}

#[allow(dead_code)] // Kept in the same place as the Java fixture helper.
fn s(doc: i32, start: i32, end: i32) -> String {
  format!("s({doc},{start},{end})")
}
