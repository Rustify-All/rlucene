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
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::index::BytesRef;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::SortFieldType;
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::util::CoreHelper;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::join::{
  CheckJoinIndex, QueryBitSetProducer, ScoreMode, ToParentBlockJoinQuery,
  ToParentBlockJoinSortField,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy,
  new_searcher_with_reader, random,
};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestBlockJoinSorting;

/// Checks child value selection independently of parent sort direction and child filtering.
#[test]
fn test_nested_sorting() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let mut docs = Vec::new();
  let mut document = Document::new();
  document.add(StringField::from_string("field2", "a", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("a"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "b", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("b"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "c", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("c"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("__type", "parent", Store::No)?);
  document.add(StringField::from_string("field1", "a", Store::No)?);
  docs.push(document);
  w.add_documents(&mut random, &mut docs)?;
  w.commit(&mut random)?;

  docs.clear();
  document = Document::new();
  document.add(StringField::from_string("field2", "c", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("c"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "d", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("d"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "e", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("e"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("__type", "parent", Store::No)?);
  document.add(StringField::from_string("field1", "b", Store::No)?);
  docs.push(document);
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  document = Document::new();
  document.add(StringField::from_string("field2", "e", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("e"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "f", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("f"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "g", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("g"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("__type", "parent", Store::No)?);
  document.add(StringField::from_string("field1", "c", Store::No)?);
  docs.push(document);
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  document = Document::new();
  document.add(StringField::from_string("field2", "g", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("g"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "h", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("h"),
  ));
  document.add(StringField::from_string("filter_1", "F", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "i", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("i"),
  ));
  document.add(StringField::from_string("filter_1", "F", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("__type", "parent", Store::No)?);
  document.add(StringField::from_string("field1", "d", Store::No)?);
  docs.push(document);
  w.add_documents(&mut random, &mut docs)?;
  w.commit(&mut random)?;

  docs.clear();
  document = Document::new();
  document.add(StringField::from_string("field2", "i", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("i"),
  ));
  document.add(StringField::from_string("filter_1", "F", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "j", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("j"),
  ));
  document.add(StringField::from_string("filter_1", "F", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "k", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("k"),
  ));
  document.add(StringField::from_string("filter_1", "F", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("__type", "parent", Store::No)?);
  document.add(StringField::from_string("field1", "f", Store::No)?);
  docs.push(document);
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  document = Document::new();
  document.add(StringField::from_string("field2", "k", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("k"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "l", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("l"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "m", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("m"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("__type", "parent", Store::No)?);
  document.add(StringField::from_string("field1", "g", Store::No)?);
  docs.push(document);
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  document = Document::new();
  document.add(StringField::from_string("field2", "m", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("m"),
  ));
  document.add(StringField::from_string("filter_1", "T", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "n", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("n"),
  ));
  document.add(StringField::from_string("filter_1", "F", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("field2", "o", Store::No)?);
  document.add(SortedDocValuesField::new(
    "field2",
    BytesRef::from_string("o"),
  ));
  document.add(StringField::from_string("filter_1", "F", Store::No)?);
  docs.push(document);
  document = Document::new();
  document.add(StringField::from_string("__type", "parent", Store::No)?);
  document.add(StringField::from_string("field1", "i", Store::No)?);
  docs.push(document);
  w.add_documents(&mut random, &mut docs)?;
  w.commit(&mut random)?;

  let searcher = new_searcher_with_reader(Arc::new(directory_reader::open_from_writer(&w.w)?))?;
  w.close(&mut random)?;
  let parent_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("__type", "parent")));
  CheckJoinIndex::check(searcher.get_index_reader().clone(), &parent_filter)?;
  let child_filter = QueryBitSetProducer::new(PrefixQuery::new(Term::from_empty("field2"))?);
  let mut query = ToParentBlockJoinQuery::new(
    PrefixQuery::new(Term::from_empty("field2"))?,
    parent_filter.clone(),
    ScoreMode::None,
  );

  // Sort parents by their lowest matching child value, in ascending order.
  let mut sort_field = ToParentBlockJoinSortField::new(
    "field2",
    SortFieldType::String,
    false,
    parent_filter.clone(),
    child_filter.clone(),
  )?;
  let mut sort = Sort::with_fields([sort_field.clone()])?;
  let mut top_docs = searcher.search_with_sort(query.clone(), 5, sort)?;
  assert_eq!(7, top_docs.total_hits().value());
  assert_eq!(5, top_docs.score_docs().len());
  assert_eq!(3, top_docs.score_docs()[0].doc());
  assert_eq!(
    "a",
    top_docs.score_docs()[0].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(7, top_docs.score_docs()[1].doc());
  assert_eq!(
    "c",
    top_docs.score_docs()[1].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(11, top_docs.score_docs()[2].doc());
  assert_eq!(
    "e",
    top_docs.score_docs()[2].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(15, top_docs.score_docs()[3].doc());
  assert_eq!(
    "g",
    top_docs.score_docs()[3].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(19, top_docs.score_docs()[4].doc());
  assert_eq!(
    "i",
    top_docs.score_docs()[4].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );

  // Select the highest child value while keeping the parents in ascending order.
  sort_field = not_equal(&sort_field, || {
    ToParentBlockJoinSortField::new_with_order(
      "field2",
      SortFieldType::String,
      false,
      true,
      parent_filter.clone(),
      child_filter.clone(),
    )
  })?;

  sort = Sort::with_fields([sort_field.clone()])?;
  top_docs = searcher.search_with_sort(query.clone(), 5, sort)?;
  assert_eq!(7, top_docs.total_hits().value());
  assert_eq!(5, top_docs.score_docs().len());
  assert_eq!(3, top_docs.score_docs()[0].doc());
  assert_eq!(
    "c",
    top_docs.score_docs()[0].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(7, top_docs.score_docs()[1].doc());
  assert_eq!(
    "e",
    top_docs.score_docs()[1].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(11, top_docs.score_docs()[2].doc());
  assert_eq!(
    "g",
    top_docs.score_docs()[2].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(15, top_docs.score_docs()[3].doc());
  assert_eq!(
    "i",
    top_docs.score_docs()[3].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(19, top_docs.score_docs()[4].doc());
  assert_eq!(
    "k",
    top_docs.score_docs()[4].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );

  // Sort parents by their highest matching child value, in descending order.
  sort_field = not_equal(&sort_field, || {
    ToParentBlockJoinSortField::new(
      "field2",
      SortFieldType::String,
      true,
      parent_filter.clone(),
      child_filter.clone(),
    )
  })?;
  sort = Sort::with_fields([sort_field.clone()])?;
  top_docs = searcher.search_with_sort(query.clone(), 5, sort)?;
  assert_eq!(top_docs.total_hits().value(), 7);
  assert_eq!(5, top_docs.score_docs().len());
  assert_eq!(27, top_docs.score_docs()[0].doc());
  assert_eq!(
    "o",
    top_docs.score_docs()[0].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(23, top_docs.score_docs()[1].doc());
  assert_eq!(
    "m",
    top_docs.score_docs()[1].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(19, top_docs.score_docs()[2].doc());
  assert_eq!(
    "k",
    top_docs.score_docs()[2].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(15, top_docs.score_docs()[3].doc());
  assert_eq!(
    "i",
    top_docs.score_docs()[3].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(11, top_docs.score_docs()[4].doc());
  assert_eq!(
    "g",
    top_docs.score_docs()[4].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );

  // Restrict matching and maximum selection to children with filter_1:T, then sort descending.
  let child_filter_1_t = QueryBitSetProducer::new(TermQuery::new(Term::from_text("filter_1", "T")));
  query = ToParentBlockJoinQuery::new(
    TermQuery::new(Term::from_text("filter_1", "T")),
    parent_filter.clone(),
    ScoreMode::None,
  );

  sort_field = not_equal(&sort_field, || {
    ToParentBlockJoinSortField::new(
      "field2",
      SortFieldType::String,
      true,
      parent_filter.clone(),
      child_filter_1_t.clone(),
    )
  })?;

  sort = Sort::with_fields([sort_field.clone()])?;
  top_docs = searcher.search_with_sort(query, 5, sort)?;
  assert_eq!(6, top_docs.total_hits().value());
  assert_eq!(5, top_docs.score_docs().len());
  assert_eq!(23, top_docs.score_docs()[0].doc());
  assert_eq!(
    "m",
    top_docs.score_docs()[0].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(27, top_docs.score_docs()[1].doc());
  assert_eq!(
    "m",
    top_docs.score_docs()[1].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(11, top_docs.score_docs()[2].doc());
  assert_eq!(
    "g",
    top_docs.score_docs()[2].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(15, top_docs.score_docs()[3].doc());
  assert_eq!(
    "g",
    top_docs.score_docs()[3].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );
  assert_eq!(7, top_docs.score_docs()[4].doc());
  assert_eq!(
    "e",
    top_docs.score_docs()[4].fields()?[0]
      .as_term_val()
      .unwrap()
      .utf8_to_string()?
  );

  not_equal(&sort_field, || {
    ToParentBlockJoinSortField::new(
      "field2",
      SortFieldType::String,
      true,
      QueryBitSetProducer::new(TermQuery::new(Term::from_text("__type", "another"))),
      child_filter_1_t.clone(),
    )
  })?;

  searcher.get_index_reader().close()?;
  dir.close()
}

fn not_equal<F>(old: &ToParentBlockJoinSortField, create: F) -> Result<ToParentBlockJoinSortField>
where
  F: Fn() -> Result<ToParentBlockJoinSortField>,
{
  let new_obj = create()?;
  assert_ne!(old, &new_obj);
  assert!(!std::ptr::eq(old, &new_obj));

  let bro = create()?;
  assert_eq!(new_obj, bro);
  assert_eq!(
    CoreHelper::calculate_hash(&new_obj),
    CoreHelper::calculate_hash(&bro)
  );
  assert!(!std::ptr::eq(&bro, &new_obj));

  assert_ne!(old, &bro);
  Ok(new_obj)
}
