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
use crate::core::document::field::Store;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::long_values_source::{
  LongValuesSource, constant, from_int_field, from_long_field,
};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::query::Query;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType, SortFiledBase};
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_searcher, new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::prelude::SliceRandom;
use rand::{Rng, RngExt};
use std::collections::HashMap;
use std::sync::Arc;

const LEAST_LONG_VALUE: i64 = 45;

struct TestLongValuesSource {
  dir: Arc<DirEnum>,
  searcher: DefaultIndexSearchCR,
}

impl TestLongValuesSource {
  fn set_up<R: Rng + ?Sized>(random: &mut R) -> Result<Self> {
    let dir = new_directory_shared(random)?;
    let writer = RandomIndexWriter::new(random, dir.clone())?;
    let num_docs = TestUtil::next_int(random, 2049, 4000);
    let mut field_to_type = HashMap::new();
    for i in 0..num_docs {
      let mut document = Document::new();
      document.add(new_text_field(
        random,
        "english",
        English::int_to_english(i),
        Store::No,
        &mut field_to_type,
      )?);
      document.add(new_text_field(
        random,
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
      if i == 545 {
        document.add(NumericDocValuesField::new("onefield", LEAST_LONG_VALUE));
      }
      writer.add_document(random, document)?;
    }
    let reader = writer.get_reader(random)?;
    writer.close(random)?;
    let searcher = new_searcher(random, reader)?;
    Ok(Self { dir, searcher })
  }

  fn tear_down(self) -> Result<()> {
    self.searcher.get_index_reader().close()?;
    self.dir.close()
  }
}

#[test]
fn test_sort_missing_zero_default() -> Result<()> {
  let mut random = random();
  let fixture = TestLongValuesSource::set_up(&mut random)?;
  // Docs with no value get the default missing value of 0.
  let onefield = from_long_field("onefield");

  // Sort decreasing.
  let results = fixture.searcher.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields([onefield.get_sort_field(true)?])?,
  )?;
  let first = results.score_docs()[0].as_field().unwrap();
  assert_eq!(Some(&LEAST_LONG_VALUE), first.fields[0].as_i64());

  // Sort increasing.
  let results = fixture.searcher.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields([onefield.get_sort_field(false)?])?,
  )?;
  let first = results.score_docs()[0].as_field().unwrap();
  assert_eq!(Some(&0), first.fields[0].as_i64());
  fixture.tear_down()
}

#[test]
fn test_sort_missing_explicit() -> Result<()> {
  let mut random = random();
  let fixture = TestLongValuesSource::set_up(&mut random)?;
  // Docs with no value get the provided missing value.
  let onefield = from_long_field("onefield");

  // Sort decreasing, missing last.
  let mut one_field_sort = onefield.get_sort_field(true)?;
  one_field_sort.set_missing_value(i64::MIN)?;

  let results = fixture.searcher.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields([one_field_sort])?,
  )?;
  let first = results.score_docs()[0].as_field().unwrap();
  assert_eq!(Some(&LEAST_LONG_VALUE), first.fields[0].as_i64());

  // Sort increasing, missing last.
  let mut one_field_sort = onefield.get_sort_field(false)?;
  one_field_sort.set_missing_value(i64::MAX)?;

  let results = fixture.searcher.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields([one_field_sort])?,
  )?;
  let first = results.score_docs()[0].as_field().unwrap();
  assert_eq!(Some(&LEAST_LONG_VALUE), first.fields[0].as_i64());
  fixture.tear_down()
}

#[test]
fn test_simple_field_equivalences() -> Result<()> {
  let mut random = random();
  let fixture = TestLongValuesSource::set_up(&mut random)?;
  for (field, field_type) in [("int", SortFieldType::Int), ("long", SortFieldType::Long)] {
    let sort = Sort::with_fields([SortField::with_reverse(
      Some(field),
      field_type,
      random.random(),
    )?])?;
    check_sorts(
      &fixture.searcher,
      &mut random,
      MatchAllDocsQuery::new().into(),
      &sort,
    )?;
  }
  fixture.tear_down()
}

#[test]
fn test_hash_code_and_equals() -> Result<()> {
  let mut random = random();
  let fixture = TestLongValuesSource::set_up(&mut random)?;
  let vs1 = from_long_field("long");
  let vs2 = from_long_field("long");
  assert_eq!(vs1, vs2);
  assert_eq!(
    CoreHelper::calculate_hash(&vs1),
    CoreHelper::calculate_hash(&vs2)
  );
  let v3 = from_long_field("int");
  assert_ne!(vs1, v3);
  fixture.tear_down()
}

#[test]
fn test_simple_field_sortables() -> Result<()> {
  let mut random = random();
  let fixture = TestLongValuesSource::set_up(&mut random)?;
  let n = at_least(&mut random, 4);
  for _ in 0..n {
    let sort = random_sort(&mut random)?;
    check_sorts(
      &fixture.searcher,
      &mut random,
      MatchAllDocsQuery::new().into(),
      &sort,
    )?;
    check_sorts(
      &fixture.searcher,
      &mut random,
      TermQuery::new(Term::from_text("english", "one")).into(),
      &sort,
    )?;
  }
  fixture.tear_down()
}

#[test]
fn test_rewrite_same() -> Result<()> {
  let mut random = random();
  let fixture = TestLongValuesSource::set_up(&mut random)?;
  let long_field = constant(1).get_sort_field(false)?;
  assert!(long_field.rewrite(&fixture.searcher)?.is_none());
  fixture.tear_down()
}

fn random_sort<R: Rng + ?Sized>(random: &mut R) -> Result<Sort> {
  let reversed = random.random();
  let mut fields = [
    SortField::with_reverse(Some("int"), SortFieldType::Int, reversed)?,
    SortField::with_reverse(Some("long"), SortFieldType::Long, reversed)?,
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
        _ => s.clone(),
      });
    } else {
      mutated.push(s.clone());
    }
  }
  Sort::with_fields(mutated)
}

fn check_sorts<R: Rng + ?Sized>(
  searcher: &DefaultIndexSearchCR,
  random: &mut R,
  query: Query,
  sort: &Sort,
) -> Result<()> {
  let size = TestUtil::next_int(random, 1, searcher.get_index_reader().max_doc()? / 5) as usize;
  let mutated_sort = convert_sort_to_sortable(random, sort)?;
  let mut actual =
    searcher.search_with_sort_score(query.clone(), size, mutated_sort.clone(), random.random())?;
  let mut expected =
    searcher.search_with_sort_score(query.clone(), size, sort.clone(), random.random())?;

  CheckHits::check_equal(&query, expected.score_docs(), actual.score_docs())?;

  if size < actual.total_hits().value() {
    expected = searcher.search_after(
      expected.score_docs()[size - 1].as_field().cloned(),
      query.clone(),
      size,
      sort.clone(),
    )?;
    actual = searcher.search_after(
      actual.score_docs()[size - 1].as_field().cloned(),
      query.clone(),
      size,
      mutated_sort,
    )?;
    CheckHits::check_equal(&query, expected.score_docs(), actual.score_docs())?;
  }
  Ok(())
}
