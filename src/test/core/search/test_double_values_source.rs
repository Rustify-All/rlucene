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
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::{
  DoubleValuesSource, DoubleValuesSourceEnum, constant, from_double_field, from_float_field,
  from_int_field, from_long_field,
};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::query::Query;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::Weight;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, is_night_mode, new_directory_shared, new_searcher, new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use crate::test_framework::core::util::{DefaultIRCRC, DefaultIndexSearchCR};
use rand::RngExt;
use std::collections::HashMap;

const LEAST_DOUBLE_VALUE: f64 = 45.72;

struct TestDoubleValuesSource;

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
#[ignore = "requires DoubleValuesSource sorting"]
fn test_sort_missing_zero_default() {}

#[test]
#[ignore = "requires DoubleValuesSource sorting"]
fn test_sort_missing_explicit() {}

#[test]
#[ignore = "requires DoubleValuesSource sorting"]
fn test_simple_field_equivalences() {}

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

  // The SCORES equality assertions require the scorer-backed value source.
}

#[test]
#[ignore = "requires DoubleValuesSource sorting and the SCORES source"]
fn test_simple_field_sortables() {}

#[test]
fn test_explanations() -> Result<()> {
  let searcher = TestDoubleValuesSource::before_class()?;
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
    // The query-backed source case requires DoubleValuesSource::from_query.
    check_explanations(&searcher, query, from_int_field("int"))?;
    check_explanations(&searcher, query, from_long_field("long"))?;
    check_explanations(&searcher, query, from_float_field("float"))?;
    check_explanations(&searcher, query, from_double_field("double"))?;
    check_explanations(&searcher, query, from_double_field("onefield"))?;
    check_explanations(&searcher, query, constant(5.45))?;
  }
  Ok(())
}

fn check_explanations<S>(searcher: &DefaultIndexSearchCR, query: &Query, source: S) -> Result<()>
where
  S: DoubleValuesSource<DefaultIRCRC>,
{
  let rewritten = source.rewrite(searcher)?;
  let rewritten_query = searcher.rewrite(query.clone())?;
  let weight = searcher.create_weight(rewritten_query, ScoreMode::CompleteNoScores, 1.0)?;
  for context in searcher.get_leaf_contexts()? {
    let Some(mut scorer) = weight.scorer(context, searcher)? else {
      continue;
    };
    let mut values = rewritten.get_values(context, None)?;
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
          values.double_value()? as f32,
          true,
          &rewritten.explain(context, doc, score_explanation)?,
        )?;
      } else {
        assert!(
          !rewritten
            .explain(context, doc, score_explanation)?
            .is_match()
        );
      }
    }
  }
  Ok(())
}

#[test]
#[ignore = "requires DoubleValuesSource::from_query"]
fn test_query_double_values_source() {}

#[test]
#[ignore = "requires DoubleValuesSource sorting"]
fn test_rewrite_same() {}
