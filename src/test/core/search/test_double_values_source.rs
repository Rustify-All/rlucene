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
use crate::core::document::double_doc_values_field::DoubleDocValuesField;
use crate::core::document::field::Store;
use crate::core::document::float_doc_values_field::FloatDocValuesField;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::{
  DoubleValuesSource, DoubleValuesSourceEnum, SCORES, constant, from_double_field,
  from_float_field, from_int_field, from_long_field, from_query, from_scorer,
};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::search::query::Query;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType, SortFiledBase};
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::search::weight::Weight;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, is_night_mode, new_directory_shared, new_searcher, new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::prelude::SliceRandom;
use rand::{Rng, RngExt};
use std::collections::HashMap;
use std::sync::LazyLock;

const LEAST_DOUBLE_VALUE: f64 = 45.72;

struct TestDoubleValuesSource;

static SEARCHER: LazyLock<DefaultIndexSearchCR> = LazyLock::new(|| {
  TestDoubleValuesSource::before_class().expect("create the DoubleValuesSource test index")
});

impl TestDoubleValuesSource {
  fn before_class() -> Result<DefaultIndexSearchCR> {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let writer = RandomIndexWriter::new(&mut random, directory)?;
    let num_docs = if is_night_mode() {
      TestUtil::next_int(&mut random, 2049, 4000)
    } else {
      at_least(&mut random, 546)
    };
    let mut field_to_type = HashMap::new();
    for i in 0..num_docs {
      let mut document = Document::new();
      document.add(new_text_field(
        &mut random,
        "english",
        English::int_to_english(i),
        Store::No,
        &mut field_to_type,
      )?);
      document.add(new_text_field(
        &mut random,
        "oddeven",
        if i % 2 == 0 { "even" } else { "odd" },
        Store::No,
        &mut field_to_type,
      )?);
      document.add(NumericDocValuesField::new(
        "int",
        i64::from(random.random::<i32>()),
      ));
      document.add(NumericDocValuesField::new("long", random.random::<i64>()));
      document.add(FloatDocValuesField::new("float", random.random::<f32>()));
      document.add(DoubleDocValuesField::new("double", random.random::<f64>()));
      if i == 545 {
        document.add(DoubleDocValuesField::new("onefield", LEAST_DOUBLE_VALUE));
      }
      writer.add_document(&mut random, document)?;
    }
    let reader = writer.get_reader(&mut random)?;
    writer.close(&mut random)?;
    new_searcher(&mut random, reader)
  }
}

#[test]
fn test_sort_missing_zero_default() -> Result<()> {
  // Docs with no value get the default missing value of 0.
  let onefield = from_double_field("onefield");

  // Sort decreasing.
  let results = SEARCHER.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields([onefield.get_sort_field(true)?])?,
  )?;
  let first = results.score_docs()[0].as_field().unwrap();
  assert_eq!(Some(&LEAST_DOUBLE_VALUE), first.fields[0].as_f64());

  // Sort increasing.
  let results = SEARCHER.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields([onefield.get_sort_field(false)?])?,
  )?;
  let first = results.score_docs()[0].as_field().unwrap();
  assert_eq!(Some(&0.0), first.fields[0].as_f64());
  Ok(())
}

#[test]
fn test_sort_missing_explicit() -> Result<()> {
  // Docs with no value get the provided missing value.
  let onefield = from_double_field("onefield");

  // Sort decreasing, missing last.
  let mut one_field_sort = onefield.get_sort_field(true)?;
  // Use the smallest positive subnormal f64.
  one_field_sort.set_missing_value(f64::from_bits(1))?;

  let results = SEARCHER.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields([one_field_sort])?,
  )?;
  let first = results.score_docs()[0].as_field().unwrap();
  assert_eq!(Some(&LEAST_DOUBLE_VALUE), first.fields[0].as_f64());

  // Sort increasing, missing last.
  let mut one_field_sort = onefield.get_sort_field(false)?;
  one_field_sort.set_missing_value(f64::MAX)?;

  let results = SEARCHER.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields([one_field_sort])?,
  )?;
  let first = results.score_docs()[0].as_field().unwrap();
  assert_eq!(Some(&LEAST_DOUBLE_VALUE), first.fields[0].as_f64());
  Ok(())
}

#[test]
fn test_simple_field_equivalences() -> Result<()> {
  let mut random = random();
  for (field, field_type) in [
    ("int", SortFieldType::Int),
    ("long", SortFieldType::Long),
    ("float", SortFieldType::Float),
    ("double", SortFieldType::Double),
  ] {
    let sort = Sort::with_fields([SortField::with_reverse(
      Some(field),
      field_type,
      random.random(),
    )?])?;
    check_sorts(&mut random, MatchAllDocsQuery::new().into(), &sort)?;
  }
  Ok(())
}

#[test]
fn test_hash_code_and_equals() {
  let vs1: DoubleValuesSourceEnum = from_double_field("double").into();
  let vs2: DoubleValuesSourceEnum = from_double_field("double").into();
  assert_eq!(vs1, vs2);
  assert_eq!(
    CoreHelper::calculate_hash(&vs1),
    CoreHelper::calculate_hash(&vs2)
  );
  let vs3: DoubleValuesSourceEnum = from_long_field("long").into();
  assert_ne!(vs1, vs3);

  assert_eq!(constant(5.0), constant(5.0));
  assert_eq!(
    CoreHelper::calculate_hash(&constant(5.0)),
    CoreHelper::calculate_hash(&constant(5.0))
  );
  assert_ne!(constant(5.0), constant(6.0));

  let scores = SCORES;
  assert_eq!(scores, SCORES);
  assert_ne!(DoubleValuesSourceEnum::from(constant(5.0)), scores);
}

#[test]
fn test_simple_field_sortables() -> Result<()> {
  let mut random = random();
  let n = at_least(&mut random, 4);
  for _ in 0..n {
    let sort = random_sort(&mut random)?;
    check_sorts(&mut random, MatchAllDocsQuery::new().into(), &sort)?;
    check_sorts(
      &mut random,
      TermQuery::new(Term::from_text("english", "one")).into(),
      &sort,
    )?;
  }
  Ok(())
}

fn random_sort<R: Rng + ?Sized>(random: &mut R) -> Result<Sort> {
  let reversed = random.random();
  let mut fields = [
    SortField::with_reverse(Some("int"), SortFieldType::Int, reversed)?,
    SortField::with_reverse(Some("long"), SortFieldType::Long, reversed)?,
    SortField::with_reverse(Some("float"), SortFieldType::Float, reversed)?,
    SortField::with_reverse(Some("double"), SortFieldType::Double, reversed)?,
    SortField::new(Some("score"), SortFieldType::Score)?,
  ];
  fields.shuffle(random);
  let num_sorts = TestUtil::next_usize(random, 1, fields.len());
  Sort::with_fields(fields.into_iter().take(num_sorts))
}

// Take a Sort, and replace any field sorts with Sortables.
fn convert_sort_to_sortable<R: Rng + ?Sized>(random: &mut R, sort: &Sort) -> Result<Sort> {
  let original = sort.get_sort();
  let mut mutated = Vec::with_capacity(original.len());
  for s in original {
    if random.random_range(0..3) > 0 {
      let reverse = s.get_type() == SortFieldType::Score || s.get_reverse();
      mutated.push(match s.get_type() {
        SortFieldType::Int => from_int_field(s.get_field().unwrap()).get_sort_field(reverse)?,
        SortFieldType::Long => from_long_field(s.get_field().unwrap()).get_sort_field(reverse)?,
        SortFieldType::Float => from_float_field(s.get_field().unwrap()).get_sort_field(reverse)?,
        SortFieldType::Double => {
          from_double_field(s.get_field().unwrap()).get_sort_field(reverse)?
        },
        SortFieldType::Score => SCORES.get_sort_field(reverse)?,
        _ => s.clone(),
      });
    } else {
      mutated.push(s.clone());
    }
  }
  Sort::with_fields(mutated)
}

fn check_sorts<R: Rng + ?Sized>(random: &mut R, query: Query, sort: &Sort) -> Result<()> {
  let size = TestUtil::next_int(random, 1, SEARCHER.get_index_reader().max_doc()? / 5) as usize;
  let mut expected =
    SEARCHER.search_with_sort_score(query.clone(), size, sort.clone(), random.random())?;
  let mutated_sort = convert_sort_to_sortable(random, sort)?;
  let mut actual =
    SEARCHER.search_with_sort_score(query.clone(), size, mutated_sort.clone(), random.random())?;

  CheckHits::check_equal(&query, expected.score_docs(), actual.score_docs())?;

  if size < actual.total_hits().value() {
    expected = SEARCHER.search_after(
      expected.score_docs()[size - 1].as_field().cloned(),
      query.clone(),
      size,
      sort.clone(),
    )?;
    actual = SEARCHER.search_after(
      actual.score_docs()[size - 1].as_field().cloned(),
      query.clone(),
      size,
      mutated_sort,
    )?;
    CheckHits::check_equal(&query, expected.score_docs(), actual.score_docs())?;
  }
  Ok(())
}

#[test]
fn test_explanations() -> Result<()> {
  let searcher = &*SEARCHER;
  let mut conjunction = Builder::new();
  conjunction.add(
    TermQuery::new(Term::from_text("english", "one")),
    Occur::Must,
  )?;
  conjunction.add(
    TermQuery::new(Term::from_text("english", "two")),
    Occur::Must,
  )?;
  let test_queries: [Query; 3] = [
    MatchAllDocsQuery::new().into(),
    TermQuery::new(Term::from_text("oddeven", "odd")).into(),
    conjunction.build().into(),
  ];

  for query in &test_queries {
    let source = from_query(TermQuery::new(Term::from_text("english", "one")).into());
    check_explanations(searcher, query, source.into())?;
    check_explanations(searcher, query, from_int_field("int").into())?;
    check_explanations(searcher, query, from_long_field("long").into())?;
    check_explanations(searcher, query, from_float_field("float").into())?;
    check_explanations(searcher, query, from_double_field("double").into())?;
    check_explanations(searcher, query, from_double_field("onefield").into())?;
    check_explanations(searcher, query, constant(5.45).into())?;
  }
  Ok(())
}

fn check_explanations(
  searcher: &DefaultIndexSearchCR,
  query: &Query,
  source: DoubleValuesSourceEnum,
) -> Result<()> {
  let rewritten = source.rewrite(searcher)?;
  let score_mode = if source.needs_scores() {
    ScoreMode::Complete
  } else {
    ScoreMode::CompleteNoScores
  };
  let rewritten_query = searcher.rewrite(query.clone())?;
  let weight = searcher.create_weight(rewritten_query, score_mode, 1.0)?;
  for context in searcher.get_leaf_contexts()? {
    let Some(mut scorer) = weight.scorer(context, searcher)? else {
      continue;
    };
    let mut values: Box<dyn DoubleValues> = rewritten.get_values(context, searcher)?.into();
    loop {
      let doc = scorer.next_doc()?;
      if doc == NO_MORE_DOCS {
        break;
      }
      let score_explanation = searcher.explain(query.clone(), context.doc_base as i32 + doc)?;
      if values.advance_exact(doc)? {
        CheckHits::verify_explanation(
          "",
          doc,
          values.double_value(Some(&mut from_scorer(&mut scorer)))? as f32,
          true,
          &rewritten.explain(context, doc, searcher, score_explanation)?,
        )?;
      } else {
        assert!(
          !rewritten
            .explain(context, doc, searcher, score_explanation)?
            .is_match()
        );
      }
    }
  }
  Ok(())
}

#[test]
fn test_query_double_values_source() -> Result<()> {
  let searcher = &*SEARCHER;
  let iterating_query = TermQuery::new(Term::from_text("english", "two"));
  let approximating_query = PhraseQuery::from_terms_no_slop("english", ["hundred", "one"])?;

  do_test_query_double_values_sources(searcher, iterating_query.into())?;
  do_test_query_double_values_sources(searcher, approximating_query.into())
}

#[test]
fn test_rewrite_same() -> Result<()> {
  let double_field = constant(1.0).get_sort_field(false)?;
  assert!(double_field.rewrite(&*SEARCHER)?.is_none());
  Ok(())
}

fn do_test_query_double_values_sources(
  searcher: &DefaultIndexSearchCR,
  query: Query,
) -> Result<()> {
  let source = from_query(query.clone()).rewrite(searcher)?;
  let query = searcher.rewrite(query)?;
  let weight = searcher.create_weight(query, ScoreMode::Complete, 1.0)?;
  for context in searcher.get_leaf_contexts()? {
    let Some(mut scorer) = weight.scorer(context, searcher)? else {
      continue;
    };
    let mut values = source.get_values(context, searcher)?;
    loop {
      let doc = scorer.next_doc()?;
      if doc == NO_MORE_DOCS {
        break;
      }
      assert!(values.advance_exact(doc)?);
      let score = f64::from(scorer.score()?);
      let value = values.double_value(None)?;
      assert!(
        (score - value).abs() <= 0.00001,
        "score {score} differs from value {value} for document {doc}"
      );
    }
  }
  Ok(())
}
