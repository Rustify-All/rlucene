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
use crate::core::document::binary_doc_values_field::BinaryDocValuesField;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::index::index_reader::IndexReader;
use crate::core::util::close::CloseableRef;
use crate::test_framework::core::util::lucene_test_case::{
  new_bytes_ref_from_string, new_directory_shared, new_searcher, new_searcher_with_reader,
  new_string_field, random,
};
use std::collections::HashMap;

use crate::core::document::double_doc_values_field::DoubleDocValuesField;
use crate::core::document::double_point::DoublePoint;
use crate::core::document::float_doc_values_field::FloatDocValuesField;
use crate::core::document::float_point::FloatPoint;
use crate::core::document::int_point::IntPoint;
use crate::core::document::long_point::LongPoint;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::index::BytesRef;
use crate::core::index::directory_reader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::search::double_values_source::{self, DoubleValuesSource};
use crate::core::search::field_comparator::FieldComparatorValue;
use crate::core::search::field_value_hit_queue::TopFieldScoreDoc;
use crate::core::search::long_values_source::{self, LongValuesSource};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::MissingValueEnum::StringFirst;
use crate::core::search::sort_field::{SortField, SortFieldType, SortFiledBase};
use crate::core::search::top_docs::TopDocsLike;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use rand::Rng;
use std::hash::DefaultHasher;
use std::sync::Arc;
use std::vec;

// Keep each sort case self-contained and focused on sorting, with its setup and checks together
// and no tracing.
/// Very simple sorting tests.
#[allow(dead_code)] // for quick search
struct TestSort;
fn assert_equals_sort(a: &Sort, b: &Sort) {
  assert!(a == b);
  assert!(b == a);

  use std::hash::{Hash, Hasher};
  let mut ha = DefaultHasher::new();
  let mut hb = DefaultHasher::new();
  a.hash(&mut ha);
  b.hash(&mut hb);
  assert_eq!(ha.finish(), hb.finish());
}
fn assert_different_sort(a: &Sort, b: &Sort) {
  assert!(a != b);
  assert!(b != a);

  use std::hash::{Hash, Hasher};
  let mut ha = DefaultHasher::new();
  let mut hb = DefaultHasher::new();
  a.hash(&mut ha);
  b.hash(&mut hb);
  assert_ne!(ha.finish(), hb.finish());
}
#[test]
fn test_equals() -> Result<()> {
  let sort_field1 = SortField::new("foo".into(), SortFieldType::String)?;

  let mut sort_field2 = SortField::new("foo".into(), SortFieldType::String)?;
  let sort1 = Sort::with_fields(vec![sort_field1])?;
  assert_equals_sort(&sort1, &Sort::with_fields(vec![sort_field2])?);

  sort_field2 = SortField::new("bar".into(), SortFieldType::String)?;
  assert_different_sort(&sort1, &Sort::with_fields(vec![sort_field2])?);

  sort_field2 = SortField::new("foo".into(), SortFieldType::Long)?;
  assert_different_sort(&sort1, &Sort::with_fields(vec![sort_field2])?);

  sort_field2 = SortField::new("foo".into(), SortFieldType::String)?;
  sort_field2.set_missing_value(StringFirst)?;
  assert_different_sort(&sort1, &Sort::with_fields(vec![sort_field2])?);

  sort_field2 = SortField::with_reverse("foo".into(), SortFieldType::String, false)?;
  assert_equals_sort(&sort1, &Sort::with_fields(vec![sort_field2])?);

  sort_field2 = SortField::with_reverse("foo".into(), SortFieldType::String, true)?;
  assert_different_sort(&sort1, &Sort::with_fields(vec![sort_field2])?);

  Ok(())
}
/// Tests sorting on type string
#[test]
fn test_string() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value",
    new_bytes_ref_from_string(&mut random, "foo")?,
  ));
  doc.add(new_string_field(
    &mut random,
    "value",
    "foo",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value",
    new_bytes_ref_from_string(&mut random, "bar")?,
  ));
  doc.add(new_string_field(
    &mut random,
    "value",
    "bar",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::String)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value);

  // 'bar' comes before 'foo'
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("bar", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("foo", v1.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests reverse sorting on type string
#[test]
fn test_string_reverse() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // doc 1: bar
  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value",
    new_bytes_ref_from_string(&mut random, "bar")?,
  ));
  doc.add(new_string_field(
    &mut random,
    "value",
    "bar",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value",
    new_bytes_ref_from_string(&mut random, "foo")?,
  ));
  doc.add(new_string_field(
    &mut random,
    "value",
    "foo",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::with_reverse(
    Some("value"),
    SortFieldType::String,
    true,
  )?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value);

  // reverse order: foo first, bar second
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("foo", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("bar", v1.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type string_val
#[test]
fn test_string_val() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();
  doc.add(BinaryDocValuesField::new(
    "value",
    new_bytes_ref_from_string(&mut random, "foo")?,
  ));
  doc.add(new_string_field(
    &mut random,
    "value",
    "foo",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(BinaryDocValuesField::new(
    "value",
    new_bytes_ref_from_string(&mut random, "bar")?,
  ));
  doc.add(new_string_field(
    &mut random,
    "value",
    "bar",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(
    Some("value"),
    SortFieldType::StringVal,
  )?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value);

  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("bar", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("foo", v1.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests reverse sorting on type string_val
#[test]
fn test_string_val_reverse() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();
  doc.add(BinaryDocValuesField::new(
    "value",
    new_bytes_ref_from_string(&mut random, "bar")?,
  ));
  doc.add(new_string_field(
    &mut random,
    "value",
    "bar",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(BinaryDocValuesField::new(
    "value",
    new_bytes_ref_from_string(&mut random, "foo")?,
  ));
  doc.add(new_string_field(
    &mut random,
    "value",
    "foo",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::with_reverse(
    Some("value"),
    SortFieldType::StringVal,
    true,
  )?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value);

  // reverse: foo first, bar second
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("foo", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("bar", v1.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type int
#[test]
fn test_int() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 300000));
  doc.add(new_string_field(
    &mut random,
    "value",
    "300000",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", -1));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 4));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Int)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("300000", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type int in reverse
#[test]
fn test_int_reverse() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 300000));
  doc.add(new_string_field(
    &mut random,
    "value",
    "300000",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", -1));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 4));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::with_reverse(
    Some("value"),
    SortFieldType::Int,
    true,
  )?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // Check descending integer order, from 300000 through 4 to -1.
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("300000", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("-1", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type int with a missing value
#[test]
fn test_int_missing() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let doc = Document::new();
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", -1));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 4));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Int)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // A missing integer sorts as zero, between -1 and 4.
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert!(v1.get("value")?.is_none());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("4", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on `i32`, specifying the missing value should be treated as `i32::MAX`.
#[test]
fn test_int_missing_last() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let doc = Document::new();
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", -1));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 4));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;

  let mut sort_field = SortField::new("value".into(), SortFieldType::Int)?;
  sort_field.set_missing_value(i32::MAX)?;
  let sort = Sort::with_fields(vec![sort_field])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // With i32::MAX as the missing value, both indexed integers sort first.
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert!(v2.get("value")?.is_none());

  ir.close()?;
  dir.close()?;
  Ok(())
}

/// Tests sorting on type long
#[test]
fn test_long() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 3_000_000_000i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "3000000000",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", -1i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 4i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Long)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // numeric: -1, 4, 3000000000
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("3000000000", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type long in reverse
#[test]
fn test_long_reverse() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // doc 1: 3000000000
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 3_000_000_000i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "3000000000",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // doc 2: -1
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", -1i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // doc 3: 4
  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 4i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::with_reverse(
    Some("value"),
    SortFieldType::Long,
    true,
  )?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // reverse numeric order: 3000000000, 4, -1
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("3000000000", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("-1", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type long with a missing value
#[test]
fn test_long_missing() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let doc = Document::new();
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", -1i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 4i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Long)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // None treated as 0 → -1, None, 4
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert!(v1.get("value")?.is_none());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("4", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on `i64`, specifying the missing value should be treated as `i64::MAX`.
#[test]
fn test_long_missing_last() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let doc = Document::new();
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", -1i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 4i64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;

  let mut sort_field = SortField::new("value".into(), SortFieldType::Long)?;
  sort_field.set_missing_value(i64::MAX)?;
  let sort = Sort::with_fields(vec![sort_field])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // Using i64::MAX puts the missing value after the indexed longs.
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert!(v2.get("value")?.is_none());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type float
#[test]
fn test_float() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // 30.1
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", 30.1f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "30.1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // -1.3
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", -1.3f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", 4.2f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Float)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // numeric: -1.3, 4.2, 30.1
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1.3", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4.2", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("30.1", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type float in reverse
#[test]
fn test_float_reverse() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // 30.1
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", 30.1f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "30.1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // -1.3
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", -1.3f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", 4.2f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::with_reverse(
    Some("value"),
    SortFieldType::Float,
    true,
  )?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // reverse: 30.1, 4.2, -1.3
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("30.1", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4.2", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("-1.3", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type float with a missing value
#[test]
fn test_float_missing() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // missing
  writer.add_document(&mut random, Document::new())?;

  // -1.3
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", -1.3f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", 4.2f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Float)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // None treated as 0 → -1.3, None, 4.2
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1.3", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert!(v1.get("value")?.is_none());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("4.2", v2.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on `f32`, specifying the missing value should be treated as `f32::MAX`.
#[test]
fn test_float_missing_last() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // missing
  writer.add_document(&mut random, Document::new())?;

  // -1.3
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", -1.3f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2
  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", 4.2f32));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;

  let mut sort_field = SortField::new("value".into(), SortFieldType::Float)?;
  sort_field.set_missing_value(f32::MAX)?;
  let sort = Sort::with_fields(vec![sort_field])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(3, td.total_hits().value);

  // `None` maps to `f32::MAX`.
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1.3", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4.2", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert!(v2.get("value")?.is_none());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type double
#[test]
fn test_double() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // 30.1
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 30.1f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "30.1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // -1.3
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", -1.3f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2333333333333
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 4.2333333333333f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2333333333333",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2333333333332
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 4.2333333333332f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2333333333332",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Double)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(4, td.total_hits().value);

  // numeric order
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1.3", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4.2333333333332", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("4.2333333333333", v2.get("value")?.unwrap().as_ref());

  let v3 = searcher
    .stored_fields()?
    .document(td.score_docs()[3].doc())?;
  assert_eq!("30.1", v3.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type double with +/- zero
#[test]
fn test_double_signed_zero() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // +0
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 0.0f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "+0",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // -0
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", -0.0f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-0",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Double)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value);

  // -0 < +0
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-0", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("+0", v1.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type double in reverse
#[test]
fn test_double_reverse() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // 30.1
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 30.1f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "30.1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // -1.3
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", -1.3f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2333333333333
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 4.2333333333333f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2333333333333",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2333333333332
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 4.2333333333332f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2333333333332",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::with_reverse(
    Some("value"),
    SortFieldType::Double,
    true,
  )?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(4, td.total_hits().value);

  // reverse numeric order
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("30.1", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4.2333333333333", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("4.2333333333332", v2.get("value")?.unwrap().as_ref());

  let v3 = searcher
    .stored_fields()?
    .document(td.score_docs()[3].doc())?;
  assert_eq!("-1.3", v3.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on type double with a missing value
#[test]
fn test_double_missing() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // missing
  writer.add_document(&mut random, Document::new())?;

  // -1.3
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", -1.3f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2333333333333
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 4.2333333333333f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2333333333333",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2333333333332
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 4.2333333333332f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2333333333332",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Double)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(4, td.total_hits().value);

  // None treated as 0
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1.3", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert!(v1.get("value")?.is_none());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("4.2333333333332", v2.get("value")?.unwrap().as_ref());

  let v3 = searcher
    .stored_fields()?
    .document(td.score_docs()[3].doc())?;
  assert_eq!("4.2333333333333", v3.get("value")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}

/// Tests sorting on `f64`, specifying the missing value should be treated as `f64::MAX`.
#[test]
fn test_double_missing_last() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // missing
  writer.add_document(&mut random, Document::new())?;

  // -1.3
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", -1.3f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "-1.3",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2333333333333
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 4.2333333333333f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2333333333333",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // 4.2333333333332
  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 4.2333333333332f64));
  doc.add(new_string_field(
    &mut random,
    "value",
    "4.2333333333332",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;

  let mut sort_field = SortField::new("value".into(), SortFieldType::Double)?;
  sort_field.set_missing_value(f64::MAX)?;
  let sort = Sort::with_fields(vec![sort_field])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(4, td.total_hits().value);

  // The missing value sorts last because its replacement is f64::MAX.
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  assert_eq!("-1.3", v0.get("value")?.unwrap().as_ref());

  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  assert_eq!("4.2333333333332", v1.get("value")?.unwrap().as_ref());

  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  assert_eq!("4.2333333333333", v2.get("value")?.unwrap().as_ref());

  let v3 = searcher
    .stored_fields()?
    .document(td.score_docs()[3].doc())?;
  assert!(v3.get("value")?.is_none());

  ir.close()?;
  dir.close()?;
  Ok(())
}
/// Tests sorting on multiple sort fields
#[test]
fn test_multi_sort() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  // doc1: foo, 0
  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value1",
    new_bytes_ref_from_string(&mut random, "foo")?,
  ));
  doc.add(NumericDocValuesField::new("value2", 0));
  doc.add(new_string_field(
    &mut random,
    "value1",
    "foo",
    Store::Yes,
    &mut field_types,
  )?);
  doc.add(new_string_field(
    &mut random,
    "value2",
    "0",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // doc2: bar, 1
  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value1",
    new_bytes_ref_from_string(&mut random, "bar")?,
  ));
  doc.add(NumericDocValuesField::new("value2", 1));
  doc.add(new_string_field(
    &mut random,
    "value1",
    "bar",
    Store::Yes,
    &mut field_types,
  )?);
  doc.add(new_string_field(
    &mut random,
    "value2",
    "1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // doc3: bar, 0
  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value1",
    new_bytes_ref_from_string(&mut random, "bar")?,
  ));
  doc.add(NumericDocValuesField::new("value2", 0));
  doc.add(new_string_field(
    &mut random,
    "value1",
    "bar",
    Store::Yes,
    &mut field_types,
  )?);
  doc.add(new_string_field(
    &mut random,
    "value2",
    "0",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  // doc4: foo, 1
  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value1",
    new_bytes_ref_from_string(&mut random, "foo")?,
  ));
  doc.add(NumericDocValuesField::new("value2", 1));
  doc.add(new_string_field(
    &mut random,
    "value1",
    "foo",
    Store::Yes,
    &mut field_types,
  )?);
  doc.add(new_string_field(
    &mut random,
    "value2",
    "1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(&mut random, doc)?;

  let ir = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Arc::new(Sort::with_fields(vec![
    SortField::new(Some("value1"), SortFieldType::String)?,
    SortField::new(Some("value2"), SortFieldType::Long)?,
  ])?);

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort.clone())?;
  assert_eq!(4, td.total_hits().value);

  // bar < foo
  let v0 = searcher
    .stored_fields()?
    .document(td.score_docs()[0].doc())?;
  let v1 = searcher
    .stored_fields()?
    .document(td.score_docs()[1].doc())?;
  let v2 = searcher
    .stored_fields()?
    .document(td.score_docs()[2].doc())?;
  let v3 = searcher
    .stored_fields()?
    .document(td.score_docs()[3].doc())?;

  assert_eq!("bar", v0.get("value1")?.unwrap().as_ref());
  assert_eq!("bar", v1.get("value1")?.unwrap().as_ref());
  assert_eq!("foo", v2.get("value1")?.unwrap().as_ref());
  assert_eq!("foo", v3.get("value1")?.unwrap().as_ref());

  // The secondary sort places 0 before 1 within both primary key groups.
  assert_eq!("0", v0.get("value2")?.unwrap().as_ref());
  assert_eq!("1", v1.get("value2")?.unwrap().as_ref());
  assert_eq!("0", v2.get("value2")?.unwrap().as_ref());
  assert_eq!("1", v3.get("value2")?.unwrap().as_ref());

  // overflow = top 1
  let td2 = searcher.search_with_sort(MatchAllDocsQuery::new(), 1, sort)?;
  assert_eq!(4, td2.total_hits().value);

  let v = searcher
    .stored_fields()?
    .document(td2.score_docs()[0].doc())?;
  assert_eq!("bar", v.get("value1")?.unwrap().as_ref());
  assert_eq!("0", v.get("value2")?.unwrap().as_ref());

  ir.close()?;
  dir.close()?;
  Ok(())
}
#[test]
fn test_rewrite() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let reader = writer.get_reader(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;
  let long_source = long_values_source::constant(1);
  let sort = Sort::with_fields([long_source.get_sort_field(false)?])?;

  assert!(sort.rewrite(&searcher)?.is_none());

  let double_source = double_values_source::constant(1.0);
  let sort = Sort::with_fields([double_source.get_sort_field(false)?])?;

  assert!(sort.rewrite(&searcher)?.is_none());

  searcher.get_index_reader().close()?;
  writer.close(&mut random)?;
  dir.close()
}
#[test]
fn test_string_ghost() -> Result<()> {
  // A ghost field has metadata but no remaining values in this segment. Sorting must handle it
  // like any other missing value.
  let mut random = random();
  do_test_string_ghost(&mut random, true)?;
  do_test_string_ghost(&mut random, false)?;
  Ok(())
}

fn do_test_string_ghost<R>(random: &mut R, indexed: bool) -> Result<()>
where
  R: Rng + ?Sized,
{
  let dir = new_directory_shared(random)?;

  let iwc = IndexWriterConfig::new()?;
  let writer = IndexWriter::new(dir.clone(), iwc)?;

  let mut field_types = HashMap::new();

  let mut doc = Document::new();
  doc.add(SortedDocValuesField::new(
    "value",
    BytesRef::from_string("foo"),
  ));
  if indexed {
    doc.add(new_string_field(
      random,
      "value",
      "foo",
      Store::Yes,
      &mut field_types,
    )?);
  }
  doc.add(StringField::from_string("id", "0", Store::No)?);
  writer.add_document(doc)?;

  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;
  writer.force_merge(1)?;

  let ir = Arc::new(directory_reader::open_from_writer(&writer)?);
  writer.close()?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::String)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value());

  match &td.score_docs()[0] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Missing))
    },
    _ => unreachable!(),
  };
  match &td.score_docs()[1] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Missing))
    },
    _ => unreachable!(),
  };

  ir.close()?;
  dir.close()?;
  Ok(())
}

#[test]
fn test_int_ghost() -> Result<()> {
  let mut random = random();
  do_test_int_ghost(&mut random, true)?;
  do_test_int_ghost(&mut random, false)?;
  Ok(())
}

fn do_test_int_ghost<R>(random: &mut R, indexed: bool) -> Result<()>
where
  R: Rng + ?Sized,
{
  let dir = new_directory_shared(random)?;

  let iwc = IndexWriterConfig::new()?;
  let writer = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 3));
  if indexed {
    doc.add(IntPoint::new("value", [3])?);
  }
  doc.add(StringField::from_string("id", "0", Store::No)?);
  writer.add_document(doc)?;

  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;
  writer.force_merge(1)?;

  let ir = Arc::new(directory_reader::open_from_writer(&writer)?);
  writer.close()?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Int)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value());

  match &td.score_docs()[0] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Int(0)))
    },
    _ => unreachable!(),
  };
  match &td.score_docs()[1] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Int(0)))
    },
    _ => unreachable!(),
  };

  ir.close()?;
  dir.close()?;
  Ok(())
}
#[test]
fn test_long_ghost() -> Result<()> {
  let mut random = random();
  do_test_long_ghost(&mut random, true)?;
  do_test_long_ghost(&mut random, false)?;
  Ok(())
}

fn do_test_long_ghost<R>(random: &mut R, indexed: bool) -> Result<()>
where
  R: Rng + ?Sized,
{
  let dir = new_directory_shared(random)?;

  let iwc = IndexWriterConfig::new()?;
  let writer = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(NumericDocValuesField::new("value", 3_i64));
  if indexed {
    doc.add(LongPoint::new("value", [3_i64])?);
  }
  doc.add(StringField::from_string("id", "0", Store::No)?);
  writer.add_document(doc)?;

  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;
  writer.force_merge(1)?;

  let ir = Arc::new(directory_reader::open_from_writer(&writer)?);
  writer.close()?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Long)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value());

  match &td.score_docs()[0] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Long(0)))
    },
    _ => unreachable!(),
  };
  match &td.score_docs()[1] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Long(0)))
    },
    _ => unreachable!(),
  };

  ir.close()?;
  dir.close()?;
  Ok(())
}
#[test]
fn test_double_ghost() -> Result<()> {
  let mut random = random();
  do_test_double_ghost(&mut random, true)?;
  do_test_double_ghost(&mut random, false)?;
  Ok(())
}

fn do_test_double_ghost<R>(random: &mut R, indexed: bool) -> Result<()>
where
  R: Rng + ?Sized,
{
  let dir = new_directory_shared(random)?;

  let iwc = IndexWriterConfig::new()?;
  let writer = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(DoubleDocValuesField::new("value", 1.25));
  if indexed {
    doc.add(DoublePoint::new("value", [1.25])?);
  }
  doc.add(StringField::from_string("id", "0", Store::No)?);
  writer.add_document(doc)?;

  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;
  writer.force_merge(1)?;

  let ir = Arc::new(directory_reader::open_from_writer(&writer)?);
  writer.close()?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Double)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value());

  match &td.score_docs()[0] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Double(0.0)))
    },
    _ => unreachable!(),
  };
  match &td.score_docs()[1] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Double(0.0)))
    },
    _ => unreachable!(),
  };

  ir.close()?;
  dir.close()?;
  Ok(())
}
#[test]
fn test_float_ghost() -> Result<()> {
  let mut random = random();
  do_test_float_ghost(&mut random, true)?;
  do_test_float_ghost(&mut random, false)?;
  Ok(())
}

fn do_test_float_ghost<R>(random: &mut R, indexed: bool) -> Result<()>
where
  R: Rng + ?Sized,
{
  let dir = new_directory_shared(random)?;

  let iwc = IndexWriterConfig::new()?;
  let writer = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(FloatDocValuesField::new("value", 1.25_f32));
  if indexed {
    doc.add(FloatPoint::new("value", [1.25_f32])?);
  }
  doc.add(StringField::from_string("id", "0", Store::No)?);
  writer.add_document(doc)?;

  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.add_document(Document::new())?;
  writer.flush()?;
  writer.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;
  writer.force_merge(1)?;

  let ir = Arc::new(directory_reader::open_from_writer(&writer)?);
  writer.close()?;

  let searcher = new_searcher_with_reader(ir.clone())?;
  let sort = Sort::with_fields(vec![SortField::new(Some("value"), SortFieldType::Float)?])?;

  let td = searcher.search_with_sort(MatchAllDocsQuery::new(), 10, sort)?;
  assert_eq!(2, td.total_hits().value());

  match &td.score_docs()[0] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Float(0.0)))
    },
    _ => unreachable!(),
  };
  match &td.score_docs()[1] {
    TopFieldScoreDoc::Field(v) => {
      assert!(matches!(&v.fields[0], FieldComparatorValue::Float(0.0)))
    },
    _ => unreachable!(),
  };

  ir.close()?;
  dir.close()?;
  Ok(())
}
