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
use crate::core::document::feature_field::FeatureField;
use crate::core::document::field::Store;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::stored_fields::StoredFields;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::top_docs::TopDocsLike;
use crate::core::search::top_field_docs::TopFieldDocs;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_index_writer_config, new_log_merge_policy_with_cfs,
  new_searcher, new_string_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::collections::HashMap;

// Test for sorting using a feature from a FeatureField.
//
// THE RULES
// 1. Avoid shared abstractions and static state in these tests.
// 2. Each test method should be self-contained and understandable.
// 3. No test methods should share code with other test methods.
// 4. No testing of things unrelated to sorting.
// 5. No tracers.
// 6. The only struct in this file should be TestFeatureSort.
#[allow(dead_code)] // for quick search
struct TestFeatureSort;

#[test]
fn test_feature() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
  let mut field_types = HashMap::new();
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 30.1)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "30.1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 1.3)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 4.2)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let searcher = new_searcher(&mut random, ir)?;
  let mut stored_fields = searcher.stored_fields()?;
  let sort = Sort::with_fields([FeatureField::new_feature_sort("field", "name")?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);
  // numeric order
  let doc = stored_fields.document(td.score_docs()[0].doc())?;
  assert_eq!(Some("30.1"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[1].doc())?;
  assert_eq!(Some("4.2"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[2].doc())?;
  assert_eq!(Some("1.3"), doc.get("value")?.as_deref());

  searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_feature_missing() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
  let mut field_types = HashMap::new();
  let doc = Document::new();
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 1.3)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 4.2)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let searcher = new_searcher(&mut random, ir)?;
  let sort = Sort::with_fields([FeatureField::new_feature_sort("field", "name")?])?;
  let mut stored_fields = searcher.stored_fields()?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);
  // A missing feature value is treated as zero.
  let doc = stored_fields.document(td.score_docs()[0].doc())?;
  assert_eq!(Some("4.2"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[1].doc())?;
  assert_eq!(Some("1.3"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[2].doc())?;
  assert!(doc.get("value")?.is_none());

  searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_feature_missing_field_in_segment() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
  let mut field_types = HashMap::new();
  let doc = Document::new();
  writer.add_document(&mut random, doc)?;
  writer.commit(&mut random)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 1.3)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 4.2)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let searcher = new_searcher(&mut random, ir)?;
  let sort = Sort::with_fields([FeatureField::new_feature_sort("field", "name")?])?;
  let mut stored_fields = searcher.stored_fields()?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);
  // A missing feature value is treated as zero.
  let doc = stored_fields.document(td.score_docs()[0].doc())?;
  assert_eq!(Some("4.2"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[1].doc())?;
  assert_eq!(Some("1.3"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[2].doc())?;
  assert!(doc.get("value")?.is_none());

  searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_feature_missing_feature_name_in_segment() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
  let mut field_types = HashMap::new();
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "different_name", 0.5)?);
  writer.add_document(&mut random, doc)?;
  writer.commit(&mut random)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 1.3)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 4.2)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let searcher = new_searcher(&mut random, ir)?;
  let sort = Sort::with_fields([FeatureField::new_feature_sort("field", "name")?])?;
  let mut stored_fields = searcher.stored_fields()?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);
  // A missing feature value is treated as zero.
  let doc = stored_fields.document(td.score_docs()[0].doc())?;
  assert_eq!(Some("4.2"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[1].doc())?;
  assert_eq!(Some("1.3"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[2].doc())?;
  assert!(doc.get("value")?.is_none());

  searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_feature_multiple_missing() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
  let mut field_types = HashMap::new();
  let doc = Document::new();
  writer.add_document(&mut random, doc)?;
  let doc = Document::new();
  writer.add_document(&mut random, doc)?;
  let doc = Document::new();
  writer.add_document(&mut random, doc)?;
  let doc = Document::new();
  writer.add_document(&mut random, doc)?;
  let doc = Document::new();
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 1.3)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 4.2)?);
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let searcher = new_searcher(&mut random, ir)?;
  let sort = Sort::with_fields([FeatureField::new_feature_sort("field", "name")?])?;
  let mut stored_fields = searcher.stored_fields()?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(7, td.total_hits().value);
  // A missing feature value is treated as zero.
  let doc = stored_fields.document(td.score_docs()[0].doc())?;
  assert_eq!(Some("4.2"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[1].doc())?;
  assert_eq!(Some("1.3"), doc.get("value")?.as_deref());
  let doc = stored_fields.document(td.score_docs()[2].doc())?;
  assert!(doc.get("value")?.is_none());
  let doc = stored_fields.document(td.score_docs()[3].doc())?;
  assert!(doc.get("value")?.is_none());
  let doc = stored_fields.document(td.score_docs()[4].doc())?;
  assert!(doc.get("value")?.is_none());
  let doc = stored_fields.document(td.score_docs()[5].doc())?;
  assert!(doc.get("value")?.is_none());
  let doc = stored_fields.document(td.score_docs()[6].doc())?;
  assert!(doc.get("value")?.is_none());

  searcher.get_index_reader().close()?;
  dir.close()
}

// This duel gives compare_bottom and compare_top some coverage.
#[test]
fn test_duel_float() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
  let num_docs = at_least(&mut random, 100);
  for _ in 0..num_docs {
    let mut doc = Document::new();
    if random.random() {
      let f = loop {
        let freq = TestUtil::next_int(&mut random, 1, FeatureField::MAX_FREQ);
        let f = FeatureField::decode_feature_value(freq as f32);
        if f >= f32::MIN_POSITIVE {
          break f;
        }
      };
      doc.add(NumericDocValuesField::new(
        "float",
        i64::from(BitUtil::float_to_int_bits(f)),
      ));
      doc.add(FeatureField::new("feature", "foo", f)?);
    }
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, r)?;

  let mut previous: Option<(TopFieldDocs, TopFieldDocs)> = None;
  loop {
    let (top_docs, feature_top_docs) = match previous {
      None => (
        searcher.search_with_sort(
          MatchAllDocsQuery::new(),
          10,
          Sort::with_fields([SortField::with_reverse(
            Some("float"),
            SortFieldType::Float,
            true,
          )?])?,
        )?,
        searcher.search_with_sort(
          MatchAllDocsQuery::new(),
          10,
          Sort::with_fields([FeatureField::new_feature_sort("feature", "foo")?])?,
        )?,
      ),
      Some((mut top_docs, mut feature_top_docs)) => {
        let after = top_docs.take_score_docs().pop().unwrap();
        let top_docs = searcher.search_after(
          Some(after.into_field().unwrap()),
          MatchAllDocsQuery::new(),
          10,
          Sort::with_fields([SortField::with_reverse(
            Some("float"),
            SortFieldType::Float,
            true,
          )?])?,
        )?;
        let feature_after = feature_top_docs.take_score_docs().pop().unwrap();
        let feature_top_docs = searcher.search_after(
          Some(feature_after.into_field().unwrap()),
          MatchAllDocsQuery::new(),
          10,
          Sort::with_fields([FeatureField::new_feature_sort("feature", "foo")?])?,
        )?;
        (top_docs, feature_top_docs)
      },
    };

    CheckHits::check_equal(
      &MatchAllDocsQuery::new().into(),
      top_docs.score_docs(),
      feature_top_docs.score_docs(),
    )?;
    if top_docs.score_docs().is_empty() {
      break;
    }
    previous = Some((top_docs, feature_top_docs));
  }

  searcher.get_index_reader().close()?;
  dir.close()
}
