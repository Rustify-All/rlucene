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
use crate::core::document::float_doc_values_field::FloatDocValuesField;
use crate::core::document::float_point::FloatPoint;
use crate::core::document::int_point::IntPoint;
use crate::core::document::int_range::IntRange;
use crate::core::document::keyword_field::KeywordField;
use crate::core::document::long_field::{LongField, new_sort_field};
use crate::core::document::long_point::LongPoint;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::stored_field::StoredField;
use crate::core::document::string_field::StringField;
use crate::core::index::BytesRef;
use crate::core::index::base_composite_reader::{
  BCRStoredFieldsImpl, BCRTermVectorsImpl, BaseCompositeReader, BaseCompositeReaderBase,
};
use crate::core::index::composite_reader::CompositeReader;
use crate::core::index::directory_reader::{self, DirectoryReader, DirectoryReaderBase};
use crate::core::index::field_info::FieldInfo;
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::filter_directory_reader::{FilterDirectoryReader, SubReaderWrapper};
use crate::core::index::index_options::IndexOptions;
use crate::core::index::index_reader::{
  CompositeReaderContextKind, IndexReader, IndexReaderBase, LeafReaderContextKind,
};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::leaf_metadata::LeafMetaData;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::field_comparator::FieldComparatorValue;
use crate::core::search::field_doc::FieldDoc;
use crate::core::search::field_value_hit_queue::TopFieldScoreDoc;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::query::Query;
use crate::core::search::score_doc::ScoreDocLike;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::MissingValueEnum::{StringFirst, StringLast};
use crate::core::search::sort_field::{SortField, SortFieldType, SortFiledBase};
use crate::core::search::sorted_numeric_selector::SortedNumericSelectorType;
use crate::core::search::sorted_set_selector::SortedSetSelectorType;
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::{self, TopDocsLike};
use crate::core::search::top_field_collector_manager::TopFieldCollectorManager;
use crate::core::search::top_field_docs::TopFieldDocs;
use crate::core::search::total_hits::Relation;
use crate::core::store::directory::Directory;
use crate::core::util::bits::Bits;
use crate::core::util::dummy::dummy_comparator::DummyComparator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::search::test_collector::ErasedLeafCollectorManager;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, at_least_usize, is_night_mode, new_directory_shared, new_index_writer_config,
  new_log_merge_policy, new_searcher_with_reader, new_searcher_with_threads,
  new_searcher_with_wrap_assert, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use rand::prelude::SliceRandom;
use rand::random_bool;
use rand_chacha::rand_core::Rng;
use std::fmt::{Display, Formatter};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestSortOptimization;

#[test]
fn test_long_sort_optimization() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut config = IndexWriterConfig::new()?;
  // Use the default codec. A random points format with very large leaves
  // might leave too few BKD leaves to exercise skipping at this index size.
  config.set_codec(TestUtil::get_default_codec());
  let writer = IndexWriter::new(dir.clone(), config)?;

  // let num_docs = at_least_usize(&mut random, 10_000);
  let num_docs = 11112;
  for i in 0..num_docs {
    let mut doc = Document::new();
    doc.add(NumericDocValuesField::new("my_field", i as i64));
    doc.add(LongPoint::new("my_field", [i as i64])?);
    writer.add_document(doc)?;
    // Flush after document 7,000 to exercise skipping across two segments.
    if i == 7000 {
      writer.flush()?;
    }
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  // Search on one thread so the number of collected hits is deterministic.
  let searcher = new_searcher_with_threads(&mut random, reader, true, true, false)?;
  let sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
  let sort = Arc::new(Sort::with_fields(vec![sort_field])?);
  let num_hits = 3;
  let total_hits_threshold = 3;
  // simple sort
  {
    let collector_manager =
      TopFieldCollectorManager::new(sort.clone(), num_hits, total_hits_threshold)?;

    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(top_docs.score_docs().len(), num_hits);

    for i in 0..num_hits {
      let field_doc = &top_docs.score_docs()[i];
      let fields = &field_doc.fields()?[0];
      let value = *fields.as_i64().expect("should be i64");
      assert_eq!(i as i64, value);
    }

    assert_eq!(
      top_docs.total_hits().relation,
      Relation::GreaterThanOrEqualTo
    );

    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }
  // paging sort with after
  {
    let after_value: i64 = 2;
    let after = FieldDoc::with_fields(2, f32::NAN, vec![after_value.into()]);
    let collector_manager =
      TopFieldCollectorManager::with_after(sort, num_hits, after, total_hits_threshold)?;

    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(top_docs.score_docs().len(), num_hits);

    for i in 0..num_hits {
      let field_doc = &top_docs.score_docs()[i];
      let fields = &field_doc.fields()?[0];
      let value = *fields.as_i64().expect("should be i64");
      assert_eq!(after_value + 1 + i as i64, value);
    }

    assert_eq!(
      top_docs.total_hits().relation,
      Relation::GreaterThanOrEqualTo
    );

    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }
  // test that if there is the secondary sort on _score, scores are filled correctly
  {
    let sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
    let sort = Sort::with_fields(vec![sort_field, SortField::get_field_score()?])?;

    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;

    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(top_docs.score_docs().len(), num_hits);

    for i in 0..num_hits {
      let field_doc = &top_docs.score_docs()[i];
      let fields = field_doc.fields()?;

      let long_val = *fields[0].as_i64().expect("should be i64");
      assert_eq!(i as i64, long_val);

      let score = *fields[1].as_f32().expect("should be f32");
      assert!((score - 1.0).abs() < 0.001);
    }

    assert_eq!(
      top_docs.total_hits().relation,
      Relation::GreaterThanOrEqualTo
    );

    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }
  // test that if numeric field is a secondary sort, no optimization is run
  {
    let sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
    let sort = Sort::with_fields(vec![SortField::get_field_score()?, sort_field])?;

    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;

    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(top_docs.score_docs().len(), num_hits);
    // assert that all documents were collected => optimization was not run
    assert_eq!(top_docs.total_hits().value, num_docs);
  }

  Ok(())
}
/// A sort on a field without points must return the expected results even
/// though it cannot skip documents using the point index.
#[test]
fn test_long_sort_optimization_on_field_not_indexed_with_points() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;

  let num_docs = at_least_usize(&mut random, 100);
  // "my_field" is not indexed with points
  for i in 0..num_docs {
    let mut doc = Document::new();
    doc.add(NumericDocValuesField::new("my_field", i as i64));
    writer.add_document(doc)?;
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;

  // Use one thread for a deterministic total hit count.
  let maybe_wrap = random.random_bool(0.5);
  let searcher =
    new_searcher_with_threads(&mut random, reader, maybe_wrap, random_bool(0.5), false)?;
  let sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
  let sort = Sort::with_fields(vec![sort_field])?;
  let num_hits = 3;
  let total_hits_threshold = 3;

  let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
  let top_docs =
    searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

  // sort still works and returns expected number of docs
  assert_eq!(top_docs.score_docs().len(), num_hits);

  // returns expected values
  for i in 0..num_hits {
    let field_doc = &top_docs.score_docs()[i];
    let fields = field_doc.fields()?;
    let long_val = *fields[0].as_i64().expect("should be i64");
    assert_eq!(i as i64, long_val);
  }

  // assert that all documents were collected => optimization was not run
  assert_eq!(top_docs.total_hits().value, num_docs);

  Ok(())
}
#[test]
fn test_sort_optimization_with_missing_values() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut config = IndexWriterConfig::new()?;
  // Use the default codec. A random points format with very large leaves
  // might leave too few BKD leaves to exercise skipping at this index size.
  config.set_codec(TestUtil::get_default_codec());
  let writer = IndexWriter::new(dir.clone(), config)?;

  let num_docs = at_least_usize(&mut random, 10_000);
  for i in 0..num_docs {
    let mut doc = Document::new();
    // miss values on every 500th document
    if i % 500 != 0 {
      doc.add(NumericDocValuesField::new("my_field", i as i64));
      doc.add(LongPoint::new("my_field", [i as i64])?);
    }
    writer.add_document(doc)?;
    // Start a second segment after the first 7,001 documents.
    if i == 7000 {
      writer.flush()?;
    }
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  // Search on one thread so the number of collected hits is deterministic.
  let searcher = new_searcher_with_threads(
    &mut random,
    reader,
    random_bool(0.5),
    random_bool(0.5),
    false,
  )?;
  let num_hits = 3;
  let total_hits_threshold = 3;

  {
    // Zero is competitive. Once the queue fills with zeros, a single
    // sort key allows pruning values greater than or equal to the cutoff.
    let mut sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
    sort_field.set_missing_value(0i64)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
    assert_eq!(top_docs.score_docs().len(), num_hits);
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }

  {
    // Both sort fields are absent, so every document ties at the competitive
    // missing value. Check that the two-key sort collects all documents.
    let mut sf1 = SortField::new(Some("my_field1"), SortFieldType::Long)?;
    let mut sf2 = SortField::new(Some("my_field2"), SortFieldType::Long)?;
    sf1.set_missing_value(0i64)?;
    sf2.set_missing_value(0i64)?;
    let sort = Sort::with_fields(vec![sf1, sf2])?;
    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
    assert_eq!(top_docs.score_docs().len(), num_hits);
    assert_eq!(top_docs.total_hits().value, num_docs);
  }

  {
    // A missing value of 100 cannot compete with the three smallest
    // indexed values, so the comparator can skip documents.
    let mut sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
    sort_field.set_missing_value(100i64)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
    assert_eq!(top_docs.score_docs().len(), num_hits);
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }

  {
    // In ascending order only missing values tied with the cursor can
    // follow it. Later document IDs qualify and skipping must still occur.
    let after_value = i64::MAX;
    let after = FieldDoc::with_fields(
      10 + random.random_range(0..1000),
      f32::NAN,
      vec![after_value.into()],
    );
    let mut sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
    sort_field.set_missing_value(i64::MAX)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let collector_manager =
      TopFieldCollectorManager::with_after(sort, num_hits, after, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
    assert_eq!(top_docs.score_docs().len(), num_hits);
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }

  {
    // In descending order missing values again tie with the cursor and
    // remain competitive. Verify that some documents are skipped.
    let after_value = i64::MAX;
    let after = FieldDoc::with_fields(
      10 + random.random_range(0..1000),
      f32::NAN,
      vec![after_value.into()],
    );
    let mut sort_field = SortField::with_reverse(Some("my_field"), SortFieldType::Long, true)?;
    sort_field.set_missing_value(i64::MAX)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let collector_manager =
      TopFieldCollectorManager::with_after(sort, num_hits, after, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
    assert_eq!(top_docs.score_docs().len(), num_hits);
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }

  {
    // In ascending order the missing value 2 precedes the cursor at 3.
    // The next page should contain only indexed values.
    let after_value: i64 = 3;
    let after = FieldDoc::with_fields(3, f32::NAN, vec![after_value.into()]);
    let mut sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
    sort_field.set_missing_value(2i64)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let collector_manager =
      TopFieldCollectorManager::with_after(sort, num_hits, after, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
    assert_eq!(top_docs.score_docs().len(), num_hits);

    for i in 0..num_hits {
      let field_doc = &top_docs.score_docs()[i];
      let fields = &field_doc.fields()?[0];
      let value = *fields.as_i64().expect("should be i64");
      assert_eq!(after_value + 1 + i as i64, value);
    }

    assert_eq!(
      top_docs.total_hits().relation,
      Relation::GreaterThanOrEqualTo
    );

    // Skip all but the first 512-point BKD leaf of the first segment,
    // and the entire second segment. Subtract one from the skipped count
    // because document 0 has no indexed point.
    let expected_skipped = (7001 - 512 - 1) + (num_docs - 7001);
    assert_non_competitive_hits_are_skipped(
      top_docs.total_hits().value,
      num_docs - expected_skipped + 1,
    )?;
  }

  Ok(())
}
#[test]
fn test_numeric_doc_values_optimization_with_missing_values() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut config = IndexWriterConfig::new()?;
  // Use the default codec. A random points format with very large leaves
  // might leave too few BKD leaves to exercise skipping at this index size.
  config.set_codec(TestUtil::get_default_codec());
  let writer = IndexWriter::new(dir.clone(), config)?;

  let num_docs = at_least_usize(&mut random, 10_000);
  let miss_values_num_docs = num_docs / 2;

  for i in 0..num_docs {
    let mut doc = Document::new();
    // Leave the field missing through the midpoint of the index.
    if i > miss_values_num_docs {
      doc.add(NumericDocValuesField::new("my_field", i as i64));
      doc.add(LongPoint::new("my_field", [i as i64])?);
    }
    writer.add_document(doc)?;
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  // Search on one thread so the number of collected hits is deterministic.
  let searcher = new_searcher_with_threads(
    &mut random,
    reader,
    random_bool(0.5),
    random_bool(0.5),
    false,
  )?;
  let num_hits = 3;
  let total_hits_threshold = 3;

  let top_docs1;
  let top_docs2;

  {
    // In descending order the missing value zero is noncompetitive.
    // Numeric doc values can skip documents that have no value.
    let mut sort_field = SortField::with_reverse(Some("my_field"), SortFieldType::Long, true)?;
    sort_field.set_missing_value(0i64)?;
    let sort = Sort::with_fields(vec![sort_field])?;

    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    top_docs1 =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
    assert_non_competitive_hits_are_skipped(top_docs1.total_hits().value, num_docs)?;
  }

  {
    // Disable point-based skipping for a reference sort with the same
    // missing value and direction.
    let mut sort_field = SortField::with_reverse(Some("my_field"), SortFieldType::Long, true)?;
    sort_field.set_missing_value(0i64)?;
    sort_field.set_optimize_sort_with_points(false);
    let sort = Sort::with_fields(vec![sort_field])?;

    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    top_docs2 =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    // Both searches must return the same document IDs and sort keys,
    // even though the optimized search collects fewer documents.
    assert_eq!(top_docs1.score_docs().len(), top_docs2.score_docs().len());
    assert_eq!(top_docs1.score_docs().len(), num_hits);

    for i in 0..num_hits {
      let fd1 = &top_docs1.score_docs()[i];
      let fd2 = &top_docs2.score_docs()[i];
      let v1 = fd1.fields()?[0].as_i64().unwrap();
      let v2 = fd2.fields()?[0].as_i64().unwrap();
      assert_eq!(v1, v2);
      assert_eq!(fd1.doc(), fd2.doc());
    }

    assert!(top_docs1.total_hits().value < top_docs2.total_hits().value);
  }

  {
    // With two comparators, the numeric doc values optimization cannot
    // discard documents just because their missing value is zero.
    let mut sf1 = SortField::with_reverse(Some("my_field"), SortFieldType::Long, true)?;
    let mut sf2 = SortField::with_reverse(Some("other"), SortFieldType::Long, true)?;
    sf1.set_missing_value(0i64)?;
    sf2.set_missing_value(0i64)?;
    let sort = Sort::with_fields(vec![sf1, sf2])?;

    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
    assert_eq!(top_docs.total_hits().value, num_docs);
  }

  Ok(())
}
#[test]
fn test_sort_optimization_equal_values() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = IndexWriterConfig::new()?;
  // Use the default codec. A random points format with very large leaves
  // might leave too few BKD leaves to exercise skipping at this index size.
  config.set_codec(TestUtil::get_default_codec());
  let writer = IndexWriter::new(dir.clone(), config)?;

  let num_docs = if is_night_mode() {
    at_least_usize(&mut random, 50_000)
  } else {
    at_least_usize(&mut random, 10_000)
  };

  for i in 1..=num_docs {
    let mut doc = Document::new();
    // All documents tie on the primary key.
    doc.add(NumericDocValuesField::new("my_field1", 100));
    doc.add(IntPoint::new("my_field1", [100])?);
    // The secondary key orders them by decreasing document ID.
    doc.add(NumericDocValuesField::new(
      "my_field2",
      (num_docs - i) as i64,
    ));
    writer.add_document(doc)?;
    // Sometimes split the index into two segments. With just one, the
    // number of collected hits is predictable.
    if i == 7000 && random.random_bool(0.5) {
      writer.flush()?;
    }
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;

  // Search on one thread so the number of collected hits is deterministic.
  let searcher = new_searcher_with_threads(
    &mut random,
    reader,
    random_bool(0.5),
    random_bool(0.5),
    false,
  )?;
  let num_hits = 3;
  let total_hits_threshold = 3;

  {
    // With one sort field, later equal values cannot improve a full queue.
    // Prune values greater than or equal to its bottom value.
    let sort_field = SortField::new(Some("my_field1"), SortFieldType::Int)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(top_docs.score_docs().len(), num_hits);

    for i in 0..num_hits {
      let fd = &top_docs.score_docs()[i];
      let fields = fd.fields()?;
      assert_eq!(*fields[0].as_i32().unwrap(), 100);
    }

    // A single segment exceeds the hit threshold on the first extra hit.
    if searcher.reader_context.leaves()?.len() == 1 {
      assert_eq!(top_docs.total_hits().value, num_hits + 1);
    }

    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }

  {
    // The same pruning rule applies on later pages. Document IDs break
    // the ties with the previous page's last hit.
    let after_value = 100_i32;
    let after_doc_id = 10 + random.random_range(0..1000);
    let sort_field = SortField::new(Some("my_field1"), SortFieldType::Int)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let after = FieldDoc::with_fields(after_doc_id, f32::NAN, vec![after_value.into()]);
    let collector_manager =
      TopFieldCollectorManager::with_after(sort, num_hits, after, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(top_docs.score_docs().len(), num_hits);
    for i in 0..num_hits {
      let fd = &top_docs.score_docs()[i];
      let fields = fd.fields()?;
      assert_eq!(*fields[0].as_i32().unwrap(), 100);
      assert!(fd.doc() > after_doc_id);
    }

    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }

  {
    // A secondary key can improve a tie. Only strictly worse primary
    // values may be skipped, so this case must collect every document.
    let sf1 = SortField::new(Some("my_field1"), SortFieldType::Int)?;
    let sf2 = SortField::new(Some("my_field2"), SortFieldType::Int)?;
    let sort = Sort::with_fields(vec![sf1, sf2])?;
    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(top_docs.score_docs().len(), num_hits);

    for i in 0..num_hits {
      let fd = &top_docs.score_docs()[i];
      let fields = fd.fields()?;
      // The first key is constant and the second orders hits from zero.
      assert_eq!(*fields[0].as_i32().unwrap(), 100);
      assert_eq!(*fields[1].as_i32().unwrap(), i as i32);
    }

    assert_eq!(top_docs.total_hits().value, num_docs);
  }

  Ok(())
}
#[test]
fn test_float_sort_optimization() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let config = IndexWriterConfig::new()?;
  let writer = IndexWriter::new(dir.clone(), config)?;

  let num_docs = at_least_usize(&mut random, 10_000);
  for i in 0..num_docs {
    let mut doc = Document::new();
    let f = i as f32;
    doc.add(FloatDocValuesField::new("my_field", f));
    doc.add(FloatPoint::new("my_field", [f])?);
    writer.add_document(doc)?;
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;

  // Search on one thread so the number of collected hits is deterministic.
  let searcher = new_searcher_with_threads(
    &mut random,
    reader,
    random_bool(0.5),
    random_bool(0.5),
    false,
  )?;
  // Check ascending order and skipping for a single float field.
  let sort_field = SortField::new(Some("my_field"), SortFieldType::Float)?;
  let sort = Sort::with_fields(vec![sort_field])?;
  let num_hits = 3;
  let total_hits_threshold = 3;

  {
    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(top_docs.score_docs().len(), num_hits);

    for i in 0..num_hits {
      let fd = &top_docs.score_docs()[i];
      let fields = fd.fields()?;
      let v = *fields[0].as_f32().expect("should be f32");
      assert!((v - i as f32).abs() < f32::EPSILON);
    }

    assert_eq!(
      top_docs.total_hits().relation,
      Relation::GreaterThanOrEqualTo
    );

    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
  }

  Ok(())
}

#[test]
/// Sorting first by document ID, then by other fields, must preserve all
/// matching documents across multiple indexes.
fn test_doc_sort_optimization_multiple_indices() -> Result<()> {
  let mut random = random();
  let num_indices = 3;
  let num_docs_in_index = at_least_usize(&mut random, 50);

  let mut dirs = Vec::with_capacity(num_indices);

  for i in 0..num_indices {
    let dir = new_directory_shared(&mut random)?;
    let mut config = IndexWriterConfig::new()?;
    // Use the default codec. A random points format with very large leaves
    // might leave too few BKD leaves to exercise skipping at this index size.
    config.set_codec(TestUtil::get_default_codec());
    let writer = IndexWriter::new(dir.clone(), config)?;
    for doc_id in 0..num_docs_in_index {
      let mut doc = Document::new();
      doc.add(NumericDocValuesField::new(
        "my_field",
        (doc_id * num_indices + i) as i64,
      ));
      writer.add_document(doc)?;
    }
    writer.flush()?;
    writer.close()?;
    dirs.push(dir);
  }

  let size = 7;
  let total_hits_threshold = 7;
  let sort = Arc::new(Sort::with_fields(vec![
    SortField::get_field_doc()?,
    SortField::new(Some("my_field"), SortFieldType::Long)?,
  ])?);

  let mut cur_num_hits;
  let mut after: Option<FieldDoc> = None;
  let mut collected_docs: usize = 0;
  let mut total_docs = 0;
  let mut num_hits = 0;

  loop {
    let mut top_docs_vec = Vec::new();
    #[allow(clippy::needless_range_loop)]
    for i in 0..num_indices {
      let reader = directory_reader::open(dirs[i].clone())?;
      // Search on one thread so the number of collected hits is deterministic.
      let searcher = new_searcher_with_threads(
        &mut random,
        reader,
        random_bool(0.5),
        random_bool(0.5),
        false,
      )?;
      let mut top_docs = if let Some(after) = after.clone() {
        let manager =
          TopFieldCollectorManager::with_after(sort.clone(), size, after, total_hits_threshold)?;
        searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &manager)?
      } else {
        let manager = TopFieldCollectorManager::new(sort.clone(), size, total_hits_threshold)?;
        searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &manager)?
      };
      for doc_id in 0..top_docs.base.score_docs.len() {
        top_docs.score_docs_mut()[doc_id].set_shard_index(i as i32)
      }
      collected_docs += top_docs.total_hits().value;
      total_docs += num_docs_in_index;
      top_docs_vec.push(top_docs.base)
    }

    let mut merged_top_docs = top_docs::merge_top_field_docs(sort.as_ref(), size, top_docs_vec)?;
    cur_num_hits = merged_top_docs.score_docs().len();
    num_hits += cur_num_hits;
    if cur_num_hits > 0 {
      let v = std::mem::take(&mut merged_top_docs.score_docs_mut()[cur_num_hits - 1]);
      match v {
        TopFieldScoreDoc::Field(field_doc) => {
          after = Some(field_doc);
        },
        _ => {
          return Err(LuceneError::illegal_state("Expected FieldDoc type"));
        },
      }
    } else {
      break;
    }
  }
  let expected_num_hits = num_docs_in_index * num_indices;
  assert_eq!(expected_num_hits, num_hits);
  assert_non_competitive_hits_are_skipped(collected_docs, total_docs)?;

  Ok(())
}
#[test]
fn test_doc_sort_optimization_with_after() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;

  let num_docs = at_least_usize(&mut random, 150);
  for i in 0..num_docs {
    let doc = Document::new();
    writer.add_document(doc)?;
    if i > 0 && i % 50 == 0 {
      writer.flush()?;
    }
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  // Search on one thread so the number of collected hits is deterministic.
  let searcher = new_searcher_with_threads(
    &mut random,
    reader,
    random_bool(0.5),
    random_bool(0.5),
    false,
  )?;
  let num_hits = 10;
  let total_hits_threshold = 10;
  let search_afters = [3, 10, num_docs - 10];

  for &after_index in &search_afters {
    let search_after = after_index as i32;
    {
      // Ascending document order can skip noncompetitive hits after the cursor.
      let sort = Sort::with_fields(vec![SortField::get_field_doc()?])?;
      let after = FieldDoc::with_fields(
        search_after,
        f32::NAN,
        vec![FieldComparatorValue::Int(search_after)],
      );
      let collector_manager =
        TopFieldCollectorManager::with_after(sort, num_hits, after, total_hits_threshold)?;
      let top_docs =
        searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
      let exp_num_hits = if after_index >= (num_docs - num_hits) {
        num_docs - after_index - 1
      } else {
        num_hits
      };
      assert_eq!(exp_num_hits, top_docs.score_docs().len());
      for (i, sd) in top_docs.score_docs().iter().enumerate() {
        assert_eq!(search_after + 1 + i as i32, sd.doc());
      }
      assert_eq!(
        top_docs.total_hits().relation,
        Relation::GreaterThanOrEqualTo
      );
      assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
    }

    // sort by _doc + _score with search after should trigger optimization
    {
      let sort = Sort::with_fields(vec![
        SortField::get_field_doc()?,
        SortField::get_field_score()?,
      ])?;
      let after = FieldDoc::with_fields(
        search_after,
        f32::NAN,
        vec![
          FieldComparatorValue::Int(search_after),
          FieldComparatorValue::Float(1.0),
        ],
      );
      let collector_manager =
        TopFieldCollectorManager::with_after(sort, num_hits, after, total_hits_threshold)?;
      let top_docs =
        searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
      let exp_num_hits = if after_index >= (num_docs - num_hits) {
        num_docs - after_index - 1
      } else {
        num_hits
      };
      assert_eq!(exp_num_hits, top_docs.score_docs().len());
      for (i, sd) in top_docs.score_docs().iter().enumerate() {
        assert_eq!(search_after + 1 + i as i32, sd.doc());
      }
      assert_eq!(
        top_docs.total_hits().relation,
        Relation::GreaterThanOrEqualTo
      );
      assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, num_docs)?;
    }

    // sort by _doc desc should not trigger optimization
    {
      let sort_field = SortField::with_reverse(None::<String>, SortFieldType::Doc, true)?;
      let sort = Sort::with_fields(vec![sort_field])?;
      let after = FieldDoc::with_fields(
        search_after,
        f32::NAN,
        vec![FieldComparatorValue::Int(search_after)],
      );
      let collector_manager =
        TopFieldCollectorManager::with_after(sort, num_hits, after, total_hits_threshold)?;
      let top_docs =
        searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;
      let exp_num_hits = if after_index < num_hits {
        after_index
      } else {
        num_hits
      };
      assert_eq!(exp_num_hits, top_docs.score_docs().len());
      for (i, sd) in top_docs.score_docs().iter().enumerate() {
        assert_eq!(search_after - 1 - i as i32, sd.doc());
      }
      // Descending document order requires collecting all matches.
      assert_eq!(num_docs, top_docs.total_hits().value);
    }
  }

  Ok(())
}

#[test]
fn test_doc_sort_optimization_with_after_collects_all_docs() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;

  let num_docs = if is_night_mode() {
    at_least_usize(&mut random, 50_000)
  } else {
    at_least_usize(&mut random, 5_000)
  };

  let multiple_segments = random.random_bool(0.5);
  let num_docs_in_segment = num_docs / 10 + random.random_range(0..(num_docs / 10).max(1));

  for i in 1..=num_docs {
    let doc = Document::new();
    writer.add_document(doc)?;
    if multiple_segments && i % num_docs_in_segment == 0 {
      writer.flush()?;
    }
  }
  writer.flush()?;

  let reader = directory_reader::open_from_writer(&writer)?;
  let searcher = new_searcher_with_reader(reader)?;
  writer.close()?;

  let mut visited_hits = 0;
  let mut after: Option<FieldDoc> = None;

  while visited_hits < num_docs {
    let batch = 1 + random.random_range(0..500);
    let sort = Sort::with_fields(vec![SortField::get_field_doc()?])?;
    let top_docs = searcher.search_after(after, MatchAllDocsQuery::new(), batch, sort)?;

    let expected_hits = std::cmp::min(num_docs - visited_hits, batch);
    assert_eq!(expected_hits, top_docs.score_docs().len());

    let last_doc = top_docs.score_docs()[expected_hits - 1].clone();
    match last_doc {
      TopFieldScoreDoc::Field(field_doc) => after = Some(field_doc),
      _ => {
        return Err(LuceneError::illegal_state(
          "Expected FieldDoc type in TopFieldScoreDoc",
        ));
      },
    }

    for sd in top_docs.score_docs() {
      assert_eq!(visited_hits, sd.doc() as usize);
      visited_hits += 1;
    }
  }

  assert_eq!(visited_hits, num_docs);
  Ok(())
}
#[test]
fn test_doc_sort_optimization() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;

  let num_docs = at_least(&mut random, 100);
  let mut seg = 1;
  for i in 0..num_docs {
    let mut doc = Document::new();
    doc.add(LongPoint::new("lf", [i as i64])?);
    doc.add(StoredField::from_i32("slf", i)?);
    doc.add(StringField::from_string(
      "tf",
      format!("seg{}", seg),
      Store::Yes,
    )?);
    writer.add_document(doc)?;
    if i > 0 && i % 50 == 0 {
      writer.flush()?;
      seg += 1;
    }
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  // Search on one thread so the number of collected hits is deterministic.
  let searcher = new_searcher_with_threads(
    &mut random,
    reader,
    random_bool(0.5),
    random_bool(0.5),
    false,
  )?;

  let num_hits = 3;
  let total_hits_threshold = 3;
  let sort = Sort::with_fields(vec![SortField::get_field_doc()?])?;

  // sort by _doc should skip all non-competitive documents
  {
    let collector_manager =
      TopFieldCollectorManager::new(sort.clone(), num_hits, total_hits_threshold)?;
    let top_docs =
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &collector_manager)?;

    assert_eq!(num_hits, top_docs.score_docs().len());
    for (i, sd) in top_docs.score_docs().iter().enumerate() {
      assert_eq!(i as i32, sd.doc());
    }

    assert_eq!(
      top_docs.total_hits().relation,
      Relation::GreaterThanOrEqualTo
    );
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, 10)?;
  }
  // sort by _doc with a bool query should skip all non-competitive documents
  {
    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;

    let lower_range = 40;

    let mut bq = Builder::new();
    bq.add(
      LongPoint::new_range_query("lf", lower_range as i64, i64::MAX)?,
      Occur::Must,
    )?;
    bq.add(TermQuery::new(Term::from_text("tf", "seg1")), Occur::Must)?;

    let top_docs = searcher.search_with_collector_manager(bq.build(), &collector_manager)?;

    assert_eq!(num_hits, top_docs.score_docs().len());

    let mut stored_fields = searcher.stored_fields()?;

    for (i, sd) in top_docs.score_docs().iter().enumerate() {
      let d = stored_fields.document(sd.doc())?;
      assert_eq!(
        &(i + lower_range).to_string(),
        d.get("slf")?.unwrap().as_ref()
      );
      assert_eq!("seg1", d.get("tf")?.unwrap().as_ref());
    }

    assert_eq!(
      top_docs.total_hits().relation,
      Relation::GreaterThanOrEqualTo
    );

    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value, 10)?;
  }
  Ok(())
}
/// Tests sorting by `_doc` through `DefaultBulkScorer`'s `score_range` path.
/// It intersects a `BitSetIterator` with the iterator from `DocComparator`, producing a
/// `BitSetConjunctionDISI`. The conjunction advances using the comparator's iterator even
/// if the bit-set iterator has already advanced past a candidate document.
#[test]
fn test_doc_sort() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;

  let num_docs = 4;

  for i in 0..num_docs {
    let mut doc = Document::new();
    doc.add(StringField::from_string(
      "id",
      format!("id{}", i),
      Store::No,
    )?);

    if i < 2 {
      doc.add(LongPoint::new("lf", [1])?);
    }

    writer.add_document(doc)?;
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;

  let may_be_wrap = random.random_bool(0.5);
  let wrap_with_assertions = random.random_bool(0.5);
  let mut searcher = new_searcher_with_threads(
    &mut random,
    reader,
    may_be_wrap,
    wrap_with_assertions,
    false,
  )?;
  searcher.set_query_cache(None);

  let num_hits = 10;
  let total_hits_threshold = 10;
  let sort = Sort::with_fields(vec![SortField::get_field_doc()?])?;

  {
    let collector_manager = TopFieldCollectorManager::new(sort, num_hits, total_hits_threshold)?;

    let mut bq = Builder::new();
    bq.add(LongPoint::new_exact_query("lf", 1)?, Occur::Must)?;
    bq.add(TermQuery::new(Term::from_text("id", "id3")), Occur::MustNot)?;

    let top_docs = searcher.search_with_collector_manager(bq.build(), &collector_manager)?;

    assert_eq!(2, top_docs.score_docs().len());
  }
  Ok(())
}

#[test]
fn test_point_validation() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;

  let mut doc = Document::new();

  doc.add(IntPoint::new("intField", [4])?);
  doc.add(NumericDocValuesField::new("intField", 4i64));

  doc.add(LongPoint::new("longField", [42i64])?);
  doc.add(NumericDocValuesField::new("longField", 42i64));

  doc.add(IntRange::new("intRange", [1], [10])?);
  doc.add(NumericDocValuesField::new("intRange", 4i64));

  writer.add_document(&mut random, doc)?;
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let maybe_wrap = random.random_bool(0.5);
  let wrap_with_assertions = random.random_bool(0.5);
  let searcher =
    new_searcher_with_wrap_assert(&mut random, reader, maybe_wrap, wrap_with_assertions)?;

  let mut long_sort_on_int_field = SortField::new("intField".into(), SortFieldType::Long)?;
  assert!(
    searcher
      .search_with_sort(
        MatchAllDocsQuery::new(),
        1,
        Sort::with_fields(vec![long_sort_on_int_field.clone()])?
      )
      .is_err()
  );

  // Without point-based optimization, a long sort can read the int field.
  long_sort_on_int_field.set_optimize_sort_with_indexed_data(false);
  searcher.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields(vec![long_sort_on_int_field])?,
  )?;

  let mut int_sort_on_long_field = SortField::new("longField".into(), SortFieldType::Int)?;
  assert!(
    searcher
      .search_with_sort(
        MatchAllDocsQuery::new(),
        1,
        Sort::with_fields(vec![int_sort_on_long_field.clone()])?
      )
      .is_err()
  );

  // The converse also works when the int sort ignores long points.
  int_sort_on_long_field.set_optimize_sort_with_indexed_data(false);
  searcher.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields(vec![int_sort_on_long_field])?,
  )?;

  let mut int_sort_on_int_range_field = SortField::new("intRange".into(), SortFieldType::Int)?;
  assert!(
    searcher
      .search_with_sort(
        MatchAllDocsQuery::new(),
        1,
        Sort::with_fields(vec![int_sort_on_int_range_field.clone()])?
      )
      .is_err()
  );

  // Disabling the optimization also avoids treating a range as one point.
  int_sort_on_int_range_field.set_optimize_sort_with_indexed_data(false);
  searcher.search_with_sort(
    MatchAllDocsQuery::new(),
    1,
    Sort::with_fields(vec![int_sort_on_int_range_field])?,
  )?;

  Ok(())
}

#[test]
fn test_max_doc_visited() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;

  let num_docs = at_least(&mut random, 10_000);
  let offset = 100 + random.random_range(0..100);
  let smallest_value = 50 + random.random_range(0..50);
  let mut flushed = false;

  for i in 0..num_docs {
    let mut doc = Document::new();
    doc.add(NumericDocValuesField::new("my_field", (i as i64) + offset));
    doc.add(LongPoint::new("my_field", [(i as i64) + offset])?);
    writer.add_document(doc)?;

    if i >= 5000 && !flushed {
      flushed = true;
      writer.flush()?;

      // Index the smallest value to the first slot of the second segment
      let mut doc = Document::new();
      doc.add(NumericDocValuesField::new(
        "my_field",
        smallest_value as i64,
      ));
      doc.add(LongPoint::new("my_field", [smallest_value as i64])?);
      writer.add_document(doc)?;
    }
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  let searcher = new_searcher_with_threads(
    &mut random,
    reader,
    random_bool(0.5),
    random_bool(0.5),
    false,
  )?;

  let sort_field = SortField::new(Some("my_field"), SortFieldType::Long)?;
  let sort = Sort::with_fields(vec![sort_field])?;
  let top_docs = searcher.search_with_sort(
    MatchAllDocsQuery::new(),
    1 + random.random_range(0..100),
    sort,
  )?;

  let fd = match &top_docs.score_docs()[0] {
    TopFieldScoreDoc::Field(f) => f,
    _ => return Err(LuceneError::illegal_state("Expected FieldDoc type")),
  };
  let value = *fd.fields[0].as_i64().expect("Expected i64");
  assert_eq!(value, smallest_value as i64);

  Ok(())
}

#[test]
fn test_random_long() -> Result<()> {
  let mut random = random();

  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;

  let mut seq_nos: Vec<i64> = Vec::new();

  let limit = if is_night_mode() { 10000 } else { 1000 };
  let iterations = limit + random.random_range(0..limit);
  seq_nos.reserve(iterations * 2);
  let mut seq_no_generator = random.random_range(0..1000) as i64;

  for _ in 0..iterations {
    let copies = if random.random_range(0..100) <= 5 {
      1
    } else {
      1 + random.random_range(0..5)
    };

    for _ in 0..copies {
      seq_nos.push(seq_no_generator);
    }

    seq_nos.push(seq_no_generator);
    seq_no_generator += 1;

    if random.random_range(0..100) <= 5 {
      seq_no_generator += random.random_range(0..10) as i64;
    }
  }

  seq_nos.shuffle(&mut random);

  let mut pending_docs = 0;

  for seq_no in &seq_nos {
    let mut doc = Document::new();
    doc.add(NumericDocValuesField::new("seq_no", *seq_no));
    doc.add(LongPoint::new("seq_no", [*seq_no])?);

    writer.add_document(doc)?;
    pending_docs += 1;

    if pending_docs > 500 && random.random_range(0..100) <= 5 {
      pending_docs = 0;
      writer.flush()?;
    }
  }

  let reverse = random.random_bool(0.5);

  writer.flush()?;

  if !reverse {
    seq_nos.sort();
  } else {
    seq_nos.sort_by(|a, b| b.cmp(a));
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  let may_be_wrap = random.random_bool(0.5);
  let wrap_with_assertions = random.random_bool(0.5);
  let searcher = new_searcher_with_threads(
    &mut random,
    reader,
    may_be_wrap,
    wrap_with_assertions,
    false,
  )?;

  let sort_field = SortField::with_reverse(Some("seq_no"), SortFieldType::Long, reverse)?;
  let mut visited_hits = 0usize;
  let mut after: Option<FieldDoc> = None;

  // test page search
  while visited_hits < seq_nos.len() {
    let batch = 1 + random.random_range(0..100);

    let query: Query = if random.random_bool(0.5) {
      MatchAllDocsQuery::new().into()
    } else {
      LongPoint::new_range_query("seq_no", 0, i64::MAX)?.into()
    };

    let mut top_docs = searcher.search_after(
      after,
      query,
      batch,
      Sort::with_fields(vec![sort_field.clone()])?,
    )?;

    let expected_hits = std::cmp::min(seq_nos.len() - visited_hits, batch);

    assert_eq!(expected_hits, top_docs.score_docs().len());

    after = top_docs.score_docs()[expected_hits - 1]
      .clone()
      .into_field();

    for sd in top_docs.take_score_docs() {
      let field_doc = sd.as_field().unwrap();
      let expected_seq_no = seq_nos[visited_hits];

      assert_eq!(expected_seq_no, *field_doc.fields[0].as_i64().unwrap());

      visited_hits += 1;
    }
  }

  // test search
  let num_hits = 1 + random.random_range(0..100);

  let manager =
    TopFieldCollectorManager::new(Sort::with_fields(vec![sort_field])?, num_hits, num_hits)?;

  let mut top_docs = searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &manager)?;

  for (i, sd) in top_docs.take_score_docs().iter().enumerate() {
    let expected_seq_no = seq_nos[i];
    let field_doc = sd.as_field().unwrap();

    assert_eq!(expected_seq_no, *field_doc.fields[0].as_i64().unwrap());
  }

  Ok(())
}
#[test]
/// Compare sorted numeric results with and without indexed-data skipping.
fn test_sort_optimization_on_sorted_numeric_field() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;

  let num_docs = at_least_usize(&mut random, 5000);
  for _ in 0..num_docs {
    let value = random.random();
    let value2 = random.random();
    let mut doc = Document::new();
    doc.add(LongField::new("my_field", value, Store::No)?);
    doc.add(LongField::new("my_field", value2, Store::No)?);
    writer.add_document(doc)?;
  }

  let reader = directory_reader::open_from_writer(&writer)?;
  writer.close()?;
  // Search on one thread so the number of collected hits is deterministic.
  let searcher = new_searcher_with_threads(&mut random, reader, true, true, false)?;

  let selector_type = if random.random_bool(0.5) {
    SortedNumericSelectorType::Min
  } else {
    SortedNumericSelectorType::Max
  };
  let reverse = random.random_bool(0.5);

  // Use the same selector and direction with skipping disabled and enabled.
  let mut sort_field = new_sort_field("my_field", reverse, selector_type)?;
  sort_field.base.set_optimize_sort_with_indexed_data(false);
  let sort = Arc::new(Sort::with_fields(vec![sort_field])?);

  let sort_field2 = new_sort_field("my_field", reverse, selector_type)?;
  let sort2 = Arc::new(Sort::with_fields(vec![sort_field2])?);

  let total_hits_threshold = 3;

  let mut expected_collected_hits: usize = 0;
  let mut collected_hits: usize = 0;
  let mut collected_hits2: usize = 0;
  let mut visited_hits = 0;
  let mut after: Option<FieldDoc> = None;

  while visited_hits < num_docs {
    let batch = 1 + random.random_range(0..100);
    let expected_hits = std::cmp::min(num_docs - visited_hits, batch);

    let mut top_docs = if let Some(after) = after.clone() {
      let manager =
        TopFieldCollectorManager::with_after(sort.clone(), batch, after, total_hits_threshold)?;
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &manager)?
    } else {
      let manager = TopFieldCollectorManager::new(sort.clone(), batch, total_hits_threshold)?;
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &manager)?
    };
    let score_docs = top_docs.score_docs();

    let top_docs2 = if let Some(after) = after.clone() {
      let manager =
        TopFieldCollectorManager::with_after(sort2.clone(), batch, after, total_hits_threshold)?;
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &manager)?
    } else {
      let manager = TopFieldCollectorManager::new(sort2.clone(), batch, total_hits_threshold)?;
      searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &manager)?
    };
    let score_docs2 = top_docs2.score_docs();

    // Each page must agree in size, sort values, and document IDs.
    assert_eq!(expected_hits, score_docs.len());
    assert_eq!(score_docs.len(), score_docs2.len());

    for i in 0..score_docs.len() {
      let fd1 = match &score_docs[i] {
        TopFieldScoreDoc::Field(f) => f,
        _ => return Err(LuceneError::illegal_state("Expected FieldDoc type")),
      };
      let fd2 = match &score_docs2[i] {
        TopFieldScoreDoc::Field(f) => f,
        _ => return Err(LuceneError::illegal_state("Expected FieldDoc type")),
      };
      assert_eq!(fd1.fields[0], fd2.fields[0]);
      assert_eq!(fd1.doc(), fd2.doc());
      visited_hits += 1;
    }

    expected_collected_hits += num_docs;
    collected_hits += top_docs.total_hits().value;
    collected_hits2 += top_docs2.total_hits().value;

    let last_doc = top_docs.base.score_docs.remove(expected_hits - 1);
    match last_doc {
      TopFieldScoreDoc::Field(fd) => after = Some(fd),
      _ => return Err(LuceneError::illegal_state("Expected FieldDoc type")),
    }
  }

  assert_eq!(visited_hits, num_docs);
  // The reference sort collects every document on every page. The
  // optimized sort should collect no more hits than that.
  assert_eq!(expected_collected_hits, collected_hits);
  assert!(collected_hits >= collected_hits2);

  Ok(())
}
fn assert_non_competitive_hits_are_skipped(collected_hits: usize, num_docs: usize) -> Result<()> {
  if collected_hits >= num_docs {
    return Err(LuceneError::illegal_state(format!(
      "Expected some non-competitive hits are skipped; got collected_hits={} num_docs={}",
      collected_hits, num_docs
    )));
  }
  Ok(())
}

#[test]
fn test_string_sort_optimization() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;
  let num_docs = at_least(&mut random, 10_000);

  for i in 0..num_docs {
    let mut doc = Document::new();
    let value = BytesRef::from(random.random_range(0..1000).to_string());
    doc.add(KeywordField::from_bytes_ref("my_field", value, Store::No)?);
    writer.add_document(doc)?;
    // Flush periodically to test multiple segments.
    if i % 2000 == 0 {
      writer.flush()?;
    }
  }

  let reader = Arc::new(directory_reader::open_from_writer(&writer)?);
  writer.close()?;

  do_test_string_sort_optimization(&mut random, reader.clone())?;
  do_test_string_sort_optimization_disabled(reader)?;
  Ok(())
}

#[test]
fn test_string_sort_optimization_with_missing_values() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = IndexWriterConfig::new()?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let writer = IndexWriter::new(dir.clone(), iwc)?;
  let num_docs = at_least(&mut random, 10_000);

  // Start with a segment in which the sort field is entirely absent.
  writer.add_document(Document::new())?;

  for i in 0..(num_docs - 2) {
    // Split the remaining documents across segments with partially missing values.
    if i % 2000 == 0 {
      writer.flush()?;
    }
    let mut doc = Document::new();
    if random.random_range(0..2) == 0 {
      let value = BytesRef::from(random.random_range(0..1000).to_string());
      doc.add(KeywordField::from_bytes_ref("my_field", value, Store::No)?);
    }
    writer.add_document(doc)?;
  }

  // End with another segment that has no values for this field.
  writer.flush()?;
  writer.add_document(Document::new())?;

  let reader = Arc::new(directory_reader::open_from_writer(&writer)?);
  writer.close()?;
  do_test_string_sort_optimization(&mut random, reader.clone())?;
  Ok(())
}
fn do_test_string_sort_optimization<DR, R>(random: &mut R, reader: DR) -> Result<()>
where
  DR: DirectoryReader + Clone + 'static + Sync,
  R: Rng + ?Sized,
  <DR as CompositeReader>::LeafReader: Send + Sync,
{
  let num_docs = reader.num_docs()? as usize;
  let num_hits = 5;

  {
    // Ascending order with missing strings last.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", false, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringLast)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let top_docs = assert_sort(random, reader.clone(), sort, num_hits, None)?;
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value(), num_docs)?;
  }

  {
    // Descending order reverses StringFirst, placing missing strings last.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", true, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringFirst)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let top_docs = assert_sort(random, reader.clone(), sort, num_hits, None)?;
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value(), num_docs)?;
  }

  {
    // Ascending order with missing strings first.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", false, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringFirst)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    assert_sort(random, reader.clone(), sort, num_hits, None)?;
  }

  {
    // Descending order reverses StringLast, placing missing strings first.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", true, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringLast)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    assert_sort(random, reader.clone(), sort, num_hits, None)?;
  }

  {
    // Page forward in ascending order with missing strings last.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", false, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringLast)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let after_value = BytesRef::from_string(if random.random_bool(0.5) {
      "23"
    } else {
      "230000000"
    });
    let after = FieldDoc::with_fields(2, f32::NAN, vec![after_value.into()]);
    let top_docs = assert_sort(random, reader.clone(), sort, num_hits, Some(after))?;
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value(), num_docs)?;
  }

  {
    // Page forward in descending order with missing strings last.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", true, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringFirst)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let after_value = BytesRef::from_string(if random.random_bool(0.5) {
      "17"
    } else {
      "170000000"
    });
    let after = FieldDoc::with_fields(2, f32::NAN, vec![after_value.into()]);
    let top_docs = assert_sort(random, reader.clone(), sort, num_hits, Some(after))?;
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value(), num_docs)?;
  }

  {
    // Repeat ascending pagination with missing strings first.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", false, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringFirst)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let after_value = BytesRef::from_string(if random.random_bool(0.5) {
      "23"
    } else {
      "230000000"
    });
    let after = FieldDoc::with_fields(2, f32::NAN, vec![after_value.into()]);
    let top_docs = assert_sort(random, reader.clone(), sort, num_hits, Some(after))?;
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value(), num_docs)?;
  }

  {
    // Repeat descending pagination with missing strings first.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", true, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringLast)?;
    let sort = Sort::with_fields(vec![sort_field])?;
    let after_value = BytesRef::from_string(if random.random_bool(0.5) {
      "17"
    } else {
      "170000000"
    });
    let after = FieldDoc::with_fields(2, f32::NAN, vec![after_value.into()]);
    let top_docs = assert_sort(random, reader.clone(), sort, num_hits, Some(after))?;
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value(), num_docs)?;
  }

  {
    // A secondary score sort still permits skipping by the primary string field.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", false, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringLast)?;
    let sort = Sort::with_fields(vec![sort_field, SortField::get_field_score()?.into()])?;
    let top_docs = assert_sort(random, reader.clone(), sort, num_hits, None)?;
    assert_non_competitive_hits_are_skipped(top_docs.total_hits().value(), num_docs)?;
  }

  {
    // With score first, the string comparator is secondary and all hits
    // must be collected.
    let mut sort_field =
      KeywordField::new_sort_field("my_field", false, SortedSetSelectorType::Min)?;
    sort_field.set_missing_value(StringLast)?;
    let sort = Sort::with_fields(vec![SortField::get_field_score()?.into(), sort_field])?;
    let top_docs = assert_sort(random, reader, sort, num_hits, None)?;
    assert_eq!(top_docs.total_hits().value(), num_docs);
  }

  Ok(())
}
fn do_test_string_sort_optimization_disabled<DR>(reader: DR) -> Result<()>
where
  DR: DirectoryReader + Clone + 'static + std::marker::Sync,
  <DR as CompositeReader>::LeafReader: std::marker::Sync,
{
  let mut sort_field = KeywordField::new_sort_field("my_field", false, SortedSetSelectorType::Min)?;
  sort_field.set_missing_value(StringLast)?;
  sort_field.set_optimize_sort_with_indexed_data(false);

  let sort = Sort::with_fields(vec![sort_field])?;
  let num_docs = reader.num_docs()?;
  let num_hits = 5;
  let total_hits_threshold = 5;

  let manager = ErasedLeafCollectorManager(TopFieldCollectorManager::new(
    sort,
    num_hits,
    total_hits_threshold,
  )?);
  let searcher = new_searcher_with_reader(reader)?;
  let top_docs = searcher.search_with_collector_manager(MatchAllDocsQuery::new(), &manager)?;

  assert_eq!(num_docs as usize, top_docs.total_hits().value());
  Ok(())
}
fn assert_sort<R, DR>(
  random: &mut R,
  reader: DR,
  mut sort: Sort,
  n: usize,
  after: Option<FieldDoc>,
) -> Result<TopFieldDocs>
where
  DR: DirectoryReader + Clone + 'static + Sync,
  R: Rng + ?Sized,
  <DR as CompositeReader>::LeafReader: Send + Sync,
{
  let top_docs = assert_search_hits(random, reader.clone(), sort.clone(), n, after.clone())?;
  let mut sort_fields = sort.take_sort();
  // A secondary sort on reverse doc ID is the best way to catch bugs if the comparator filters
  // too aggressively
  sort_fields.push(SortField::with_reverse::<String>(None, SortFieldType::Doc, true)?.into());

  let after2 = match after {
    Some(after) => {
      let mut after_fields = after.fields;
      after_fields.push(i32::MAX.into());
      Some(FieldDoc::with_fields(
        after.base.doc,
        after.base.score,
        after_fields,
      ))
    },
    None => None,
  };

  assert_search_hits(random, reader, Sort::with_fields(sort_fields)?, n, after2)?;
  Ok(top_docs)
}

fn assert_search_hits<R, DR>(
  random: &mut R,
  reader: DR,
  sort: Sort,
  n: usize,
  after: Option<FieldDoc>,
) -> Result<TopFieldDocs>
where
  DR: DirectoryReader + Clone + 'static + std::marker::Sync,
  R: Rng + ?Sized,
  <DR as CompositeReader>::LeafReader: Send + Sync,
{
  let indexed_reader = SortTestDirectoryReader::new(reader.clone(), IndexVisibility::Visible)?;
  let searcher = new_searcher_with_reader(indexed_reader)?;
  let query = MatchAllDocsQuery::new();
  macro_rules! search_both {
    ($manager:expr) => {{
      let manager = ErasedLeafCollectorManager($manager);
      let top_docs = searcher.search_with_collector_manager(query.clone(), &manager)?;
      // Hide indexed data and search on a single thread for a deterministic
      // reference count without the string sort optimization.
      let unoptimized_reader = SortTestDirectoryReader::new(reader, IndexVisibility::Hidden)?;
      let unoptimized_searcher =
        new_searcher_with_threads(random, unoptimized_reader, true, true, false)?;
      let unoptimized_top_docs =
        unoptimized_searcher.search_with_collector_manager(query.clone(), &manager)?;
      (top_docs, unoptimized_top_docs)
    }};
  }
  let (top_docs, unoptimized_top_docs) = if let Some(after) = after {
    search_both!(TopFieldCollectorManager::with_after(sort, n, after, n)?)
  } else {
    search_both!(TopFieldCollectorManager::new(sort, n, n)?)
  };

  CheckHits::check_equal(
    &query.into(),
    unoptimized_top_docs.score_docs(),
    top_docs.score_docs(),
  )?;
  Ok(top_docs)
}
/// Lets both searches use the same reader type while hiding indexed data from the reference search.
#[derive(Clone, Copy)]
enum IndexVisibility {
  Visible,
  Hidden,
}

struct SortTestSubReaderWrapper(IndexVisibility);

impl<LR> SubReaderWrapper<LR> for SortTestSubReaderWrapper
where
  LR: LeafReader + Clone,
{
  type LeafReader1 = Self::LeafReader2;

  fn wrap_readers(&self, readers: &[LR]) -> Result<Vec<Self::LeafReader1>> {
    self.default_wrap_readers(readers.to_vec())
  }

  type LeafReader2 = SortTestLeafReader<LR>;

  fn wrap(&self, reader: LR) -> Result<Self::LeafReader2> {
    SortTestLeafReader::new(reader, self.0)
  }
}
#[derive(Clone)]
struct SortTestLeafReader<LR>
where
  LR: LeafReader,
{
  in_: LR,
  index_base: IndexReaderBase,
  index_visibility: IndexVisibility,
}
impl<LR> SortTestLeafReader<LR>
where
  LR: LeafReader,
{
  fn new(in_: LR, index_visibility: IndexVisibility) -> Result<Self> {
    let index_base = IndexReaderBase::new();
    in_.register_parent_reader(&index_base)?;
    Ok(Self {
      in_,
      index_base,
      index_visibility,
    })
  }
}

impl<LR> IndexReader for SortTestLeafReader<LR>
where
  LR: LeafReader,
{
  type ContextKind = LeafReaderContextKind;

  type TermVectors = LR::TermVectors;

  fn term_vectors(&self) -> Result<Self::TermVectors> {
    self.ensure_open()?;
    self.in_.term_vectors()
  }

  fn max_doc(&self) -> Result<i32> {
    self.in_.max_doc()
  }

  fn num_docs(&self) -> Result<i32> {
    self.in_.num_docs()
  }

  type StoredFields = LR::StoredFields;

  fn stored_fields(&self) -> Result<Self::StoredFields> {
    self.ensure_open()?;
    self.in_.stored_fields()
  }

  fn do_close(&self) -> Result<()> {
    self.in_.close()
  }

  type ReaderCacheHelper = LR::ReaderCacheHelper;

  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    match self.index_visibility {
      IndexVisibility::Visible => self.in_.get_reader_cache_helper(),
      IndexVisibility::Hidden => Ok(None),
    }
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    IndexReader::doc_freq(&self.in_, term)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    self.in_.total_term_freq(term)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    IndexReader::get_sum_doc_freq(&self.in_, field)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    IndexReader::get_doc_count(&self.in_, field)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    IndexReader::get_sum_total_term_freq(&self.in_, field)
  }

  fn index_base(&self) -> &IndexReaderBase {
    &self.index_base
  }
}

impl<LR> Display for SortTestLeafReader<LR>
where
  LR: LeafReader,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl<LR> LeafReader for SortTestLeafReader<LR>
where
  LR: LeafReader,
{
  type CacheHelper = LR::CacheHelper;

  fn get_core_cache_helper(&self) -> Result<Option<Self::CacheHelper>> {
    match self.index_visibility {
      IndexVisibility::Visible => self.in_.get_core_cache_helper(),
      IndexVisibility::Hidden => Ok(None),
    }
  }

  type Terms = LR::Terms;

  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    match self.index_visibility {
      IndexVisibility::Visible => self.in_.terms(field),
      IndexVisibility::Hidden => Ok(None),
    }
  }

  type NumericDocValues = LR::NumericDocValues;

  fn get_numeric_doc_values(&self, field: &str) -> Result<Option<Self::NumericDocValues>> {
    self.ensure_open()?;
    self.in_.get_numeric_doc_values(field)
  }

  type BinaryDocValues = LR::BinaryDocValues;

  fn get_binary_doc_values(&self, field: &str) -> Result<Option<Self::BinaryDocValues>> {
    self.ensure_open()?;
    self.in_.get_binary_doc_values(field)
  }

  type SortedDocValues = LR::SortedDocValues;

  fn get_sorted_doc_values(&self, field: &str) -> Result<Option<Self::SortedDocValues>> {
    self.ensure_open()?;
    self.in_.get_sorted_doc_values(field)
  }

  type SortedNumericDocValues = LR::SortedNumericDocValues;

  fn get_sorted_numeric_doc_values(
    &self,
    field: &str,
  ) -> Result<Option<Self::SortedNumericDocValues>> {
    self.ensure_open()?;
    self.in_.get_sorted_numeric_doc_values(field)
  }

  type SortedSetDocValues = LR::SortedSetDocValues;

  fn get_sorted_set_doc_values(&self, field: &str) -> Result<Option<Self::SortedSetDocValues>> {
    self.ensure_open()?;
    self.in_.get_sorted_set_doc_values(field)
  }

  type NormNumericDocValues = LR::NormNumericDocValues;

  fn get_norm_values(&self, field: &str) -> Result<Option<Self::NormNumericDocValues>> {
    self.ensure_open()?;
    self.in_.get_norm_values(field)
  }

  type DocValuesSkipper = LR::DocValuesSkipper;

  fn get_doc_values_skipper(&self, field: &str) -> Result<Option<Self::DocValuesSkipper>> {
    self.ensure_open()?;
    self.in_.get_doc_values_skipper(field)
  }

  type FloatVectorValues = LR::FloatVectorValues;

  fn get_float_vector_values(&self, field: &str) -> Result<Option<Self::FloatVectorValues>> {
    self.ensure_open()?;
    self.in_.get_float_vector_values(field)
  }

  type ByteVectorValues = LR::ByteVectorValues;

  fn get_byte_vector_values(&self, field: &str) -> Result<Option<Self::ByteVectorValues>> {
    self.ensure_open()?;
    self.in_.get_byte_vector_values(field)
  }

  fn search_nearest_vectors_f32<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<f32>>,
  {
    let target = target.into();
    self
      .in_
      .search_nearest_vectors_f32(field, target, knn_collector, accept_docs)
  }

  fn search_nearest_vectors_u8<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<u8>>,
  {
    let target = target.into();
    self
      .in_
      .search_nearest_vectors_u8(field, target, knn_collector, accept_docs)
  }

  fn get_field_infos(&self) -> Result<Arc<FieldInfos>> {
    let infos = self.in_.get_field_infos()?;
    if matches!(self.index_visibility, IndexVisibility::Visible) {
      return Ok(infos);
    }
    let mut new_infos = Vec::with_capacity(infos.size());

    for fi in infos.iter() {
      let attributes = fi.attributes().as_ref().clone();
      let no_index_fi = FieldInfo::new(
        fi.name.clone(),
        fi.number,
        false,
        false,
        false,
        IndexOptions::None,
        *fi.get_doc_values_type(),
        *fi.doc_values_skip_index_type(),
        fi.get_doc_values_gen(),
        attributes,
        0,
        0,
        0,
        0,
        VectorEncoding::FLOAT32(4),
        VectorSimilarityFunction::DotProduct,
        fi.is_soft_deletes_field(),
        fi.is_parent_field(),
      )?;
      new_infos.push(Arc::new(no_index_fi));
    }
    Ok(Arc::new(FieldInfos::new(new_infos)?))
  }

  type Bits = LR::Bits;

  fn get_live_docs(&self) -> Result<Option<Self::Bits>> {
    self.in_.get_live_docs()
  }

  type PointValues = LR::PointValues;

  fn get_point_values(&self, field: &str) -> Result<Option<Self::PointValues>> {
    match self.index_visibility {
      IndexVisibility::Visible => self.in_.get_point_values(field),
      IndexVisibility::Hidden => Ok(None),
    }
  }

  fn get_metadata(&self) -> Result<&LeafMetaData> {
    self.in_.get_metadata()
  }
}

struct SortTestDirectoryReader<DR>
where
  DR: DirectoryReader,
{
  in_: DR,
  base: BaseCompositeReaderBase<SortTestLeafReader<DR::LeafReader>>,
  index_base: IndexReaderBase,
}
impl<DR> SortTestDirectoryReader<DR>
where
  DR: DirectoryReader,
{
  fn new(in_: DR, index_visibility: IndexVisibility) -> Result<Self> {
    let wrap = SortTestSubReaderWrapper(index_visibility);
    let wrap_readers = wrap.wrap_readers(in_.get_sequential_sub_readers())?;
    let index_base = IndexReaderBase::new();
    let base_composite_reader_base: BaseCompositeReaderBase<SortTestLeafReader<_>> =
      BaseCompositeReaderBase::new::<DummyComparator>(wrap_readers, None, &index_base)?;
    Ok(Self {
      in_,
      base: base_composite_reader_base,
      index_base,
    })
  }
}

impl<DR> DirectoryReader for SortTestDirectoryReader<DR>
where
  DR: DirectoryReader,
{
  type DirectoryReader = DR::DirectoryReader;

  fn do_open_if_changed(&self) -> Result<Option<Self::DirectoryReader>> {
    let v = self.in_.do_open_if_changed()?;
    self.wrap_directory_reader(v)
  }

  fn do_open_if_changed_with_commit<IC>(
    &self,
    commit: Option<&IC>,
  ) -> Result<Option<Self::DirectoryReader>>
  where
    IC: crate::core::index::index_commit::IndexCommit<Directory = Arc<Self::Directory>>,
  {
    let v = self.in_.do_open_if_changed_with_commit(commit)?;
    self.wrap_directory_reader(v)
  }

  fn do_open_if_changed_with_deletes(
    &self,
    writer: &Arc<IndexWriter<Self::Directory>>,
    apply_deletes: bool,
  ) -> Result<Option<Self::DirectoryReader>> {
    let v = self
      .in_
      .do_open_if_changed_with_deletes(writer, apply_deletes)?;
    self.wrap_directory_reader(v)
  }

  fn get_version(&self) -> Result<i64> {
    self.in_.get_version()
  }

  fn is_current(&self) -> Result<bool> {
    self.in_.is_current()
  }

  type IndexCommit = DR::IndexCommit;

  fn get_index_commit(&self) -> Result<Self::IndexCommit> {
    self.in_.get_index_commit()
  }

  type Directory = DR::Directory;

  fn directory(&self) -> &DirectoryReaderBase<Self::Directory> {
    self.in_.directory()
  }
}

impl<DR> BaseCompositeReader for SortTestDirectoryReader<DR> where DR: DirectoryReader {}

impl<DR> CompositeReader for SortTestDirectoryReader<DR>
where
  DR: DirectoryReader,
{
  type LeafReader = SortTestLeafReader<DR::LeafReader>;
  type SubReader = Self::LeafReader;

  fn get_sequential_sub_readers(&self) -> &[Self::SubReader] {
    self.base.get_sequential_sub_readers()
  }

  fn visit_leaves<F>(&self, visitor: &mut F) -> Result<()>
  where
    F: FnMut(&Self::LeafReader) -> Result<()>,
  {
    for reader in self.get_sequential_sub_readers() {
      visitor(reader)?;
    }
    Ok(())
  }
}

impl<DR> IndexReader for SortTestDirectoryReader<DR>
where
  DR: DirectoryReader,
{
  type ContextKind = CompositeReaderContextKind;

  type TermVectors = BCRTermVectorsImpl<<Self as CompositeReader>::LeafReader>;

  fn term_vectors(&self) -> Result<Self::TermVectors> {
    self.base.term_vector(self)
  }

  fn max_doc(&self) -> Result<i32> {
    Ok(self.base.max_doc())
  }

  fn num_docs(&self) -> Result<i32> {
    self.base.num_docs()
  }

  type StoredFields = BCRStoredFieldsImpl<<Self as CompositeReader>::LeafReader>;

  fn stored_fields(&self) -> Result<Self::StoredFields> {
    self.base.stored_fields(self)
  }

  fn do_close(&self) -> Result<()> {
    self.in_.close()
  }

  type ReaderCacheHelper = DR::ReaderCacheHelper;

  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    self.in_.get_reader_cache_helper()
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    self.base.doc_freq(term, self)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    self.base.total_term_freq(term, self)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    self.base.get_sum_doc_freq(field, self)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    self.base.get_doc_count(field, self)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    self.base.get_sum_total_term_freq(field, self)
  }

  fn index_base(&self) -> &IndexReaderBase {
    &self.index_base
  }
}

impl<DR> Display for SortTestDirectoryReader<DR>
where
  DR: DirectoryReader,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl<DR> FilterDirectoryReader for SortTestDirectoryReader<DR>
where
  DR: DirectoryReader,
{
  type Delegate = DR;

  fn get_delegate(&self) -> &Self::Delegate {
    &self.in_
  }

  type WrapDirectoryReader = DR::DirectoryReader;

  fn do_wrap_directory_reader(
    &self,
    _in_: Option<<Self::Delegate as DirectoryReader>::DirectoryReader>,
  ) -> Result<Option<Self::WrapDirectoryReader>> {
    Err(LuceneError::unsupported_operation(""))
  }
}
