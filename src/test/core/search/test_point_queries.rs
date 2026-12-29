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
use crate::core::codecs::Codecs;
use crate::core::document::binary_point::BinaryPoint;
use crate::core::document::document::Document;
use crate::core::document::double_point::DoublePoint;
use crate::core::document::field::Store::No;
use crate::core::document::field_type::FieldType;
use crate::core::document::float_point::FloatPoint;
use crate::core::document::int_point::IntPoint;
use crate::core::document::long_point::LongPoint;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::sorted_numeric_doc_values_field::SortedNumericDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::index::BytesRef;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::multi_doc_values::MultiDocValues;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::point_values::{MAX_INDEX_DIMENSIONS, MAX_NUM_BYTES};
use crate::core::index::term::Term;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::index_searcher::{self, IndexSearcher};
use crate::core::search::point_in_set_query::{
  DefaultPointInSetQuery, PointInSetBase, PointInSetBaseEnum, PointInSetQuery,
};
use crate::core::search::point_range_query::{PointRangeBase, PointRangeQuery};
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_scorer_supplier::SupplierNode;
use crate::core::search::score_mode::ScoreMode::CompleteNoScores;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::util::CoreHelper;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::bits::Bits;
#[cfg(feature = "nightly")]
use crate::core::util::bkd::bkd_config::BKDConfig;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::numeric_utils::NumericUtils;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::fixed_bit_set_collector::FixedBitSetCollector;
pub use crate::test_framework::core::search::point::{
  MultiDimIntPointInSetQuery, PointRangeQueryBaseImpl,
};
use crate::test_framework::core::util::lucene_test_case::{
  at_least, at_least_usize, create_temp_dir_with_prefix, new_directory_shared, new_fs_directory,
  new_index_writer_config, new_index_writer_config_with_analyzer, new_searcher,
  new_searcher_with_reader, new_searcher_with_wrap, new_string_field, random, random_from_seed,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::Rng;
use rand::RngExt;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, LazyLock};
use std::thread;
use std::vec;

#[allow(dead_code)] // for quick search
pub struct TestPointQueries;

// Vary the center and width of the random value domain to exercise narrow ranges too.
struct PointValueRange {
  value_mid: i64,
  value_range: i64,
}

static POINT_VALUE_RANGE: LazyLock<PointValueRange> = LazyLock::new(|| {
  let mut random = random();
  if random.random_bool(0.5) {
    PointValueRange {
      value_mid: random.random(),
      value_range: if random.random_bool(0.5) {
        // Wide range
        random.random_range(1..i32::MAX as i64)
      } else {
        // Narrow range
        random.random_range(1..100_000)
      },
    }
  } else {
    // All longs
    PointValueRange {
      value_mid: 0,
      value_range: 0,
    }
  }
});

#[test]
fn test_basic_ints() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mock = MockAnalyzer::new(&mut random);
  let iwc = IndexWriterConfig::with_analyzer(mock)?;
  let w = IndexWriter::new(dir.clone(), iwc)?;

  {
    let mut doc = Document::new();
    doc.add(IntPoint::new("point", [-7])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(IntPoint::new("point", [0])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(IntPoint::new("point", [3])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = index_searcher::from_reader(r)?;

  assert_eq!(
    2,
    searcher.count(IntPoint::new_range_query("point", -8, 1)?)?
  );

  assert_eq!(
    3,
    searcher.count(IntPoint::new_range_query("point", -7, 3)?)?
  );

  assert_eq!(1, searcher.count(IntPoint::new_exact_query("point", -7)?)?);

  assert_eq!(0, searcher.count(IntPoint::new_exact_query("point", -6)?)?);
  w.close()?;
  Ok(())
}
#[test]
fn test_basic_floats() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mock = MockAnalyzer::new(&mut random);
  let iwc = IndexWriterConfig::with_analyzer(mock)?;
  let w = IndexWriter::new(dir.clone(), iwc)?;

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [-7.0f32])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [0.0f32])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [3.0f32])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = index_searcher::from_reader(r)?;

  assert_eq!(
    2,
    searcher.count(FloatPoint::new_range_query("point", -8.0f32, 1.0f32)?)?
  );

  assert_eq!(
    3,
    searcher.count(FloatPoint::new_range_query("point", -7.0f32, 3.0f32)?)?
  );

  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query("point", -7.0f32)?)?
  );

  assert_eq!(
    0,
    searcher.count(FloatPoint::new_exact_query("point", -6.0f32)?)?
  );

  w.close()?;
  Ok(())
}
#[test]
fn test_basic_longs() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mock = MockAnalyzer::new(&mut random);
  let iwc = IndexWriterConfig::with_analyzer(mock)?;
  let w = IndexWriter::new(dir.clone(), iwc)?;

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("point", [-7i64])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("point", [0i64])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("point", [3i64])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = index_searcher::from_reader(r)?;

  assert_eq!(
    2,
    searcher.count(LongPoint::new_range_query("point", -8i64, 1i64)?)?
  );

  assert_eq!(
    3,
    searcher.count(LongPoint::new_range_query("point", -7i64, 3i64)?)?
  );

  assert_eq!(
    1,
    searcher.count(LongPoint::new_exact_query("point", -7i64)?)?
  );

  assert_eq!(
    0,
    searcher.count(LongPoint::new_exact_query("point", -6i64)?)?
  );

  w.close()?;
  Ok(())
}
#[test]
fn test_basic_doubles() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mock = MockAnalyzer::new(&mut random);
  let iwc = IndexWriterConfig::with_analyzer(mock)?;
  let w = IndexWriter::new(dir.clone(), iwc)?;

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [-7.0f64])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [0.0f64])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [3.0f64])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = index_searcher::from_reader(r)?;

  assert_eq!(
    2,
    searcher.count(DoublePoint::new_range_query("point", -8.0f64, 1.0f64)?)?
  );

  assert_eq!(
    3,
    searcher.count(DoublePoint::new_range_query("point", -7.0f64, 3.0f64)?)?
  );

  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query("point", -7.0f64)?)?
  );

  assert_eq!(
    0,
    searcher.count(DoublePoint::new_exact_query("point", -6.0f64)?)?
  );

  w.close()?;
  Ok(())
}
#[test]
fn test_crazy_doubles() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mock = MockAnalyzer::new(&mut random);
  let iwc = IndexWriterConfig::with_analyzer(mock)?;
  let w = IndexWriter::new(dir.clone(), iwc)?;

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [f64::NEG_INFINITY])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [-0.0f64])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [0.0f64])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [BitUtil::F64_MIN_VALUE])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [f64::MAX])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [f64::INFINITY])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("point", [f64::NAN])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = index_searcher::from_reader(r)?;

  // exact queries
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query("point", f64::NEG_INFINITY)?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query("point", -0.0f64)?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query("point", 0.0f64)?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query(
      "point",
      BitUtil::F64_MIN_VALUE
    )?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query("point", f64::MAX)?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query("point", f64::INFINITY)?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query("point", f64::NAN)?)?
  );

  // set query
  let set = [
    f64::MAX,
    f64::NAN,
    0.0f64,
    f64::NEG_INFINITY,
    BitUtil::F64_MIN_VALUE,
    -0.0f64,
    f64::INFINITY,
  ];
  assert_eq!(
    7,
    searcher.count(DoublePoint::new_set_query("point", set)?)?
  );

  // ranges
  assert_eq!(
    2,
    searcher.count(DoublePoint::new_range_query(
      "point",
      f64::NEG_INFINITY,
      -0.0f64
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(DoublePoint::new_range_query("point", -0.0f64, 0.0f64)?)?
  );

  assert_eq!(
    2,
    searcher.count(DoublePoint::new_range_query(
      "point",
      0.0f64,
      BitUtil::F64_MIN_VALUE
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(DoublePoint::new_range_query(
      "point",
      BitUtil::F64_MIN_VALUE,
      f64::MAX
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(DoublePoint::new_range_query(
      "point",
      f64::MAX,
      f64::INFINITY
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(DoublePoint::new_range_query(
      "point",
      f64::INFINITY,
      f64::NAN
    )?)?
  );

  w.close()?;
  Ok(())
}
#[test]
fn test_crazy_floats() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mock = MockAnalyzer::new(&mut random);
  let iwc = IndexWriterConfig::with_analyzer(mock)?;
  let w = IndexWriter::new(dir.clone(), iwc)?;

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [f32::NEG_INFINITY])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [-0.0f32])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [0.0f32])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [BitUtil::F32_MIN_VALUE])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [f32::MAX])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [f32::INFINITY])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", [f32::NAN])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = index_searcher::from_reader(r)?;

  // exact queries
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query("point", f32::NEG_INFINITY)?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query("point", -0.0f32)?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query("point", 0.0f32)?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query(
      "point",
      BitUtil::F32_MIN_VALUE
    )?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query("point", f32::MAX)?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query("point", f32::INFINITY)?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query("point", f32::NAN)?)?
  );

  // set query
  let set = [
    f32::MAX,
    f32::NAN,
    0.0f32,
    f32::NEG_INFINITY,
    BitUtil::F32_MIN_VALUE,
    -0.0f32,
    f32::INFINITY,
  ];
  assert_eq!(7, searcher.count(FloatPoint::new_set_query("point", set)?)?);

  // ranges
  assert_eq!(
    2,
    searcher.count(FloatPoint::new_range_query(
      "point",
      f32::NEG_INFINITY,
      -0.0f32
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(FloatPoint::new_range_query("point", -0.0f32, 0.0f32)?)?
  );

  assert_eq!(
    2,
    searcher.count(FloatPoint::new_range_query(
      "point",
      0.0f32,
      BitUtil::F32_MIN_VALUE
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(FloatPoint::new_range_query(
      "point",
      BitUtil::F32_MIN_VALUE,
      f32::MAX
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(FloatPoint::new_range_query(
      "point",
      f32::MAX,
      f32::INFINITY
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(FloatPoint::new_range_query(
      "point",
      f32::INFINITY,
      f32::NAN
    )?)?
  );

  w.close()?;
  Ok(())
}
#[test]
fn test_all_equal() -> Result<()> {
  let mut random = random();
  let num_values = at_least_usize(&mut random, 1000);
  let value = random_value(&mut random);
  let values = vec![value; num_values];
  verify_longs(&mut random, &values, None)
}
#[test]
fn test_random_longs_tiny() -> Result<()> {
  let mut random = random();
  // Keep all points in one BKD leaf for this case.
  do_test_random_longs(&mut random, 10)
}
#[test]
fn test_random_longs_medium() -> Result<()> {
  let mut random = random();
  do_test_random_longs(&mut random, 1000)
}

#[test]
fn test_random_longs_big() -> Result<()> {
  let mut random = random();
  do_test_random_longs(&mut random, 20_000)
}

fn do_test_random_longs<R>(random: &mut R, count: usize) -> Result<()>
where
  R: Rng + ?Sized,
{
  let num_values = TestUtil::next_usize(random, count, count * 2);
  let mut values = vec![0i64; num_values];
  let mut ids = vec![0; num_values];
  let single_valued = random.random_bool(0.5);
  let same_value_pct = random.random_range(0..100);

  let mut id = 0;
  for ord in 0..num_values {
    if ord > 0 && random.random_range(0..100) < same_value_pct {
      // Reuse an earlier value to create ties.
      values[ord] = values[random.random_range(0..ord)];
    } else {
      values[ord] = random_value(random);
    }

    ids[ord] = id;
    if single_valued || random.random_range(0..2) == 1 {
      id += 1;
    }
  }

  verify_longs(random, &values, Some(&ids))
}
#[test]
fn test_long_encode() -> Result<()> {
  let mut random = random();

  for _ in 0..10_000 {
    let v: i64 = random.random();
    let mut tmp = [0u8; 8];

    NumericUtils::long_to_sortable_bytes(v, &mut tmp, 0);
    let v2 = NumericUtils::sortable_bytes_to_long(&tmp, 0);

    assert_eq!(v, v2, "got bytes={:?}", tmp);
  }

  Ok(())
}
// Check the point query against the original long values.
fn verify_longs<R>(random: &mut R, values: &[i64], ids: Option<&[usize]>) -> Result<()>
where
  R: Rng + ?Sized,
{
  let mut iwc = new_index_writer_config(random)?;

  // Avoid quadratic merging by increasing the flush size with the input size.
  let mbd = iwc.get_max_buffered_docs();
  let min_buffered_docs = (values.len() / 100) as i32;
  if mbd != -1 && mbd < min_buffered_docs {
    iwc.set_max_buffered_docs(min_buffered_docs);
  }
  iwc.set_codec(get_codec());
  // TODO: Use virus-checking directory variants after the equivalent
  // FSDirectory and in-memory wrappers are implemented.
  let dir = if values.len() > 100000 {
    new_fs_directory(
      random,
      create_temp_dir_with_prefix("test_random_longs_big")?,
    )?
  } else {
    new_directory_shared(random)?
  };

  // Often leave no values missing. An inverse BKD visitor requires exactly one point per document
  // and cannot be selected if even one document lacks a point.
  let missing_pct = if random.random_bool(0.5) {
    0
  } else {
    random.random_range(0..100)
  };
  let deleted_pct = random.random_range(0..100);

  let mut missing = bit_set::BitSet::new();
  let mut deleted = bit_set::BitSet::new();
  let mut doc: Option<Document> = None;
  let mut last_id = None;
  let mut field_to_type: HashMap<String, FieldType> = HashMap::new();
  let w = IndexWriter::new(dir.clone(), iwc)?;
  #[allow(clippy::needless_range_loop)]
  for ord in 0..values.len() {
    let id = match ids {
      Some(v) => v[ord],
      None => ord,
    };

    if Some(id) != last_id {
      if random.random_range(0..100) < missing_pct {
        missing.insert(id);
      }

      if let Some(doc) = doc.take() {
        w.add_document(doc)?;
        if random.random_range(0..100) < deleted_pct {
          let id_to_delete = random.random_range(0..id);
          w.delete_documents_with_terms(vec![Term::new("id", id_to_delete.to_string())])?;
          deleted.insert(id_to_delete);
        }
      }

      let mut new_doc = Document::new();
      new_doc.add(new_string_field(
        random,
        "id",
        id.to_string(),
        No,
        &mut field_to_type,
      )?);
      new_doc.add(NumericDocValuesField::new("id", id as i64));
      doc = Some(new_doc);
      last_id = Some(id);
    }

    if !missing.contains(id) {
      let value = values[id];
      doc
        .as_mut()
        .expect("document should be initialized before adding point values")
        .add(LongPoint::new("sn_value", [value])?);

      let mut bytes = [0u8; 8];
      NumericUtils::long_to_sortable_bytes(value, &mut bytes, 0);
      doc
        .as_mut()
        .expect("document should be initialized before adding point values")
        .add(BinaryPoint::new("ss_value", [bytes])?);
    }
  }

  if let Some(doc) = doc {
    w.add_document(doc)?;
  }

  if random.random_bool(0.5) {
    w.force_merge(1)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let max_doc = r.max_doc()?;
  w.close()?;

  let num_threads = TestUtil::next_int(random, 2, 5);
  let iters = at_least(random, 100);
  let failed = AtomicBool::new(false);

  thread::scope(|scope| -> Result<()> {
    let mut handles = Vec::with_capacity(num_threads as usize);

    for _ in 0..num_threads {
      let dir = dir.clone();
      let failed = &failed;
      let missing = &missing;
      let deleted = &deleted;
      let seed = random.next_u64();

      handles.push(scope.spawn(move || -> Result<()> {
        let mut random = random_from_seed(seed);
        let r = Arc::new(directory_reader::open(dir)?);
        let searcher = new_searcher_with_reader(r.clone())?;

        for _ in 0..iters {
          if failed.load(Ordering::SeqCst) {
            break;
          }

          let mut lower = random_value(&mut random);
          let mut upper = random_value(&mut random);
          if upper < lower {
            std::mem::swap(&mut lower, &mut upper);
          }

          let query: Query = if random.random_bool(0.5) {
            LongPoint::new_range_query("sn_value", lower, upper)?.into()
          } else {
            let mut lower_bytes = vec![0u8; 8];
            let mut upper_bytes = vec![0u8; 8];
            NumericUtils::long_to_sortable_bytes(lower, &mut lower_bytes, 0);
            NumericUtils::long_to_sortable_bytes(upper, &mut upper_bytes, 0);
            BinaryPoint::new_range_query("ss_value", lower_bytes, upper_bytes)?.into()
          };

          let hits = searcher
            .search_with_collector_manager(query, &FixedBitSetCollector::create_manager(max_doc))?;

          let mut doc_id_to_id = MultiDocValues::get_numeric_values(r.clone(), "id")?
            .ok_or_else(|| LuceneError::illegal_state("missing id numeric doc values"))?;

          loop {
            let doc_id = doc_id_to_id.next_doc()?;
            if doc_id == NO_MORE_DOCS {
              break;
            }
            let id = doc_id_to_id.long_value()? as usize;
            let expected = !missing.contains(id)
              && !deleted.contains(id)
              && values[id] >= lower
              && values[id] <= upper;

            // Both the range query and the reference compare the exact indexed integers, so they
            // must agree on every document.
            if hits.get(doc_id as usize)? != expected {
              failed.store(true, Ordering::SeqCst);
              return Err(LuceneError::illegal_state(format!(
                "id={} docID={} value={} range={} TO {} expected {} but got {}",
                id,
                doc_id,
                values[id],
                lower,
                upper,
                expected,
                hits.get(doc_id as usize)?
              )));
            }
          }
        }

        Ok(())
      }));
    }

    for handle in handles {
      handle
        .join()
        .map_err(|_| LuceneError::illegal_state("verify_longs query thread panicked"))??;
    }

    Ok(())
  })?;

  Ok(())
}
#[test]
fn test_random_binary_tiny() -> Result<()> {
  let mut random = random();
  do_test_random_binary(&mut random, 10)
}

#[test]
fn test_random_binary_medium() -> Result<()> {
  let mut random = random();
  do_test_random_binary(&mut random, 1000)
}

fn do_test_random_binary<R>(random: &mut R, count: usize) -> Result<()>
where
  R: Rng + ?Sized,
{
  let num_values = TestUtil::next_usize(random, count, count * 2);
  let num_bytes_per_dim = TestUtil::next_usize(random, 2, MAX_NUM_BYTES);
  let num_dims = TestUtil::next_usize(random, 1, MAX_INDEX_DIMENSIONS);
  let same_value_pct = random.random_range(0..100);

  let mut doc_values: Vec<Vec<Vec<u8>>> = Vec::with_capacity(num_values);
  let single_valued = random.random_bool(0.5);
  let mut ids = vec![0; num_values];

  let mut id = 0;
  for ord in 0..num_values {
    if ord > 0 && random.random_range(0..100) < same_value_pct {
      // Reuse all dimensions of a previously generated point.
      doc_values.push(doc_values[random.random_range(0..ord)].clone());
    } else {
      // Generate fresh bytes for each dimension.
      let mut values = Vec::with_capacity(num_dims);
      for _ in 0..num_dims {
        let mut value = vec![0u8; num_bytes_per_dim];
        random.fill_bytes(&mut value);
        values.push(value);
      }
      doc_values.push(values);
    }

    ids[ord] = id;
    if single_valued || random.random_range(0..2) == 1 {
      id += 1;
    }
  }

  // Verify the indexed points against the original byte arrays.
  verify_binary(random, &doc_values, &ids, num_bytes_per_dim)
}

fn verify_binary<R>(
  random: &mut R,
  doc_values: &[Vec<Vec<u8>>],
  ids: &[usize],
  num_bytes_per_dim: usize,
) -> Result<()>
where
  R: Rng + ?Sized,
{
  let mut iwc = new_index_writer_config(random)?;

  let num_dims = doc_values[0].len();
  let bytes_per_dim = doc_values[0][0].len();

  // Tiny flushes on a large input could make merging quadratic.
  let mbd = iwc.get_max_buffered_docs();
  let min_buffered_docs = (doc_values.len() / 100) as i32;
  if mbd != -1 && mbd < min_buffered_docs {
    iwc.set_max_buffered_docs(min_buffered_docs);
  }
  iwc.set_codec(get_codec());
  let dir = if doc_values.len() > 100000 {
    new_fs_directory(
      random,
      create_temp_dir_with_prefix("test_random_binary_big")?,
    )?
  } else {
    new_directory_shared(random)?
  };
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let num_values = doc_values.len();
  let missing_pct = random.random_range(0..100);
  let deleted_pct = random.random_range(0..100);

  let mut missing = bit_set::BitSet::new();
  let mut deleted = bit_set::BitSet::new();

  let mut doc: Option<Document> = None;
  let mut last_id = None;
  let mut field_to_type: HashMap<String, FieldType> = HashMap::new();
  for ord in 0..num_values {
    let id = ids[ord];

    if Some(id) != last_id {
      if random.random_range(0..100) < missing_pct {
        missing.insert(id);
      }

      if let Some(doc) = doc.take() {
        w.add_document(doc)?;
        if random.random_range(0..100) < deleted_pct {
          let id_to_delete = random.random_range(0..id);
          w.delete_documents_with_terms(vec![Term::new("id", id_to_delete.to_string())])?;
          deleted.insert(id_to_delete);
        }
      }

      let mut new_doc = Document::new();
      new_doc.add(new_string_field(
        random,
        "id",
        id.to_string(),
        No,
        &mut field_to_type,
      )?);
      new_doc.add(NumericDocValuesField::new("id", id as i64));
      doc = Some(new_doc);
      last_id = Some(id);
    }

    if !missing.contains(id) {
      doc
        .as_mut()
        .expect("document should be initialized before adding point values")
        .add(BinaryPoint::new("value", &doc_values[ord])?);
    }
  }

  if let Some(doc) = doc {
    w.add_document(doc)?;
  }

  if random.random_bool(0.5) {
    w.force_merge(1)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let max_doc = r.max_doc()?;
  w.close()?;

  let num_threads = TestUtil::next_int(random, 2, 5);
  let iters = at_least(random, 100);

  let failed = AtomicBool::new(false);

  thread::scope(|scope| -> Result<()> {
    let mut handles = Vec::with_capacity(num_threads as usize);

    for _ in 0..num_threads {
      let dir = dir.clone();
      let failed = &failed;
      let missing = &missing;
      let deleted = &deleted;
      let seed = random.next_u64();

      handles.push(scope.spawn(move || -> Result<()> {
        let mut random = random_from_seed(seed);
        let r = Arc::new(directory_reader::open(dir)?);
        let searcher = new_searcher_with_reader(r.clone())?;

        for _ in 0..iters {
          if failed.load(Ordering::SeqCst) {
            break;
          }

          let mut lower = vec![vec![0u8; bytes_per_dim]; num_dims];
          let mut upper = vec![vec![0u8; bytes_per_dim]; num_dims];

          for dim in 0..num_dims {
            random.fill_bytes(&mut lower[dim]);
            random.fill_bytes(&mut upper[dim]);

            if lower[dim].as_slice() > upper[dim].as_slice() {
              std::mem::swap(&mut lower[dim], &mut upper[dim]);
            }
          }

          let query = BinaryPoint::new_range_query_multi_dim("value", &lower, &upper)?;
          let hits = searcher
            .search_with_collector_manager(query, &FixedBitSetCollector::create_manager(max_doc))?;

          let mut expected = bit_set::BitSet::new();
          for ord in 0..num_values {
            let id = ids[ord];
            if !missing.contains(id)
              && !deleted.contains(id)
              && matches(num_bytes_per_dim, &lower, &upper, &doc_values[ord])
            {
              expected.insert(id);
            }
          }

          let mut doc_id_to_id = MultiDocValues::get_numeric_values(r.clone(), "id")?
            .ok_or_else(|| LuceneError::illegal_state("missing id numeric doc values"))?;

          let mut fail_count = 0;
          loop {
            let doc_id = doc_id_to_id.next_doc()?;
            if doc_id == NO_MORE_DOCS {
              break;
            }
            let id = doc_id_to_id.long_value()? as usize;
            if hits.get(doc_id as usize)? != expected.contains(id) {
              fail_count += 1;
            }
          }

          if fail_count != 0 {
            failed.store(true, Ordering::SeqCst);
            return Err(LuceneError::illegal_state(format!(
              "{} hits were wrong",
              fail_count
            )));
          }
        }

        Ok(())
      }));
    }

    for handle in handles {
      handle
        .join()
        .map_err(|_| LuceneError::illegal_state("verify_binary query thread panicked"))??;
    }

    Ok(())
  })?;

  Ok(())
}
fn matches(bytes_per_dim: usize, lower: &[Vec<u8>], upper: &[Vec<u8>], value: &[Vec<u8>]) -> bool {
  for dim in 0..value.len() {
    // A point below the lower bound or above the upper bound in any dimension is outside the box.
    if value[dim][0..bytes_per_dim] < lower[dim][0..bytes_per_dim]
      || value[dim][0..bytes_per_dim] > upper[dim][0..bytes_per_dim]
    {
      return false;
    }
  }
  true
}

fn random_value<R>(random: &mut R) -> i64
where
  R: Rng + ?Sized,
{
  if POINT_VALUE_RANGE.value_range == 0 {
    random.random()
  } else {
    POINT_VALUE_RANGE.value_mid.wrapping_add(
      random.random_range(-POINT_VALUE_RANGE.value_range..=POINT_VALUE_RANGE.value_range),
    )
  }
}
#[test]
fn test_min_max_long() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("value", [i64::MIN])?);
    w.add_document(&mut random, doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("value", [i64::MAX])?);
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    1,
    searcher.count(LongPoint::new_range_query("value", i64::MIN, 0i64)?)?
  );

  assert_eq!(
    1,
    searcher.count(LongPoint::new_range_query("value", 0i64, i64::MAX)?)?
  );

  assert_eq!(
    2,
    searcher.count(LongPoint::new_range_query("value", i64::MIN, i64::MAX)?)?
  );
  Ok(())
}
fn to_utf8(s: &str) -> &[u8] {
  s.as_bytes()
}
// Right zero pads
fn to_utf8_padded(s: &str, length: usize) -> Result<Vec<u8>> {
  let bytes = s.as_bytes();

  if length < bytes.len() {
    return Err(LuceneError::illegal_argument(format!(
      "length={} but string's UTF8 bytes has length={}",
      length,
      bytes.len()
    )));
  }

  let mut result = vec![0u8; length];
  let copy_source = &bytes[0..bytes.len()];
  result[..copy_source.len()].copy_from_slice(copy_source);
  Ok(result)
}

#[test]
fn test_basic_sorted_set() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    let mut doc = Document::new();
    doc.add(BinaryPoint::new("value", [to_utf8("abc")])?);
    w.add_document(&mut random, doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(BinaryPoint::new("value", [to_utf8("def")])?);
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8("aaa"),
      to_utf8("bbb")
    )?)?
  );

  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8_padded("c", 3)?,
      to_utf8_padded("e", 3)?
    )?)?
  );

  assert_eq!(
    2,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8_padded("a", 3)?,
      to_utf8_padded("z", 3)?
    )?)?
  );

  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8_padded("", 3)?,
      to_utf8("abc")
    )?)?
  );

  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8_padded("a", 3)?,
      to_utf8("abc")
    )?)?
  );

  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8_padded("a", 3)?,
      to_utf8("abb")
    )?)?
  );

  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8("def"),
      to_utf8("zzz")
    )?)?
  );

  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8("def"),
      to_utf8_padded("z", 3)?
    )?)?
  );

  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8("deg"),
      to_utf8_padded("z", 3)?
    )?)?
  );
  w.close(&mut random)?;
  Ok(())
}

#[test]
fn test_long_min_max_numeric() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("value", [i64::MIN])?);
    w.add_document(&mut random, doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("value", [i64::MAX])?);
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    2,
    searcher.count(LongPoint::new_range_query("value", i64::MIN, i64::MAX)?)?
  );

  assert_eq!(
    1,
    searcher.count(LongPoint::new_range_query("value", i64::MIN, i64::MAX - 1)?)?
  );

  assert_eq!(
    1,
    searcher.count(LongPoint::new_range_query("value", i64::MIN + 1, i64::MAX)?)?
  );

  assert_eq!(
    0,
    searcher.count(LongPoint::new_range_query(
      "value",
      i64::MIN + 1,
      i64::MAX - 1
    )?)?
  );

  w.close(&mut random)?;
  Ok(())
}
#[test]
fn test_long_min_max_sorted_set() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("value", [i64::MIN])?);
    w.add_document(&mut random, doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("value", [i64::MAX])?);
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    2,
    searcher.count(LongPoint::new_range_query("value", i64::MIN, i64::MAX)?)?
  );

  assert_eq!(
    1,
    searcher.count(LongPoint::new_range_query("value", i64::MIN, i64::MAX - 1)?)?
  );

  assert_eq!(
    1,
    searcher.count(LongPoint::new_range_query("value", i64::MIN + 1, i64::MAX)?)?
  );

  assert_eq!(
    0,
    searcher.count(LongPoint::new_range_query(
      "value",
      i64::MIN + 1,
      i64::MAX - 1
    )?)?
  );

  w.close(&mut random)?;
  Ok(())
}

#[test]
fn test_sorted_set_no_ords_match() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    let mut doc = Document::new();
    doc.add(BinaryPoint::new("value", [to_utf8("a")])?);
    w.add_document(&mut random, doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(BinaryPoint::new("value", [to_utf8("z")])?);
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_range_query(
      "value",
      to_utf8("m"),
      to_utf8("m")
    )?)?
  );

  w.close(&mut random)?;
  Ok(())
}

#[test]
fn test_numeric_no_values_match() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    let mut doc = Document::new();
    doc.add(SortedNumericDocValuesField::new("value", 17));
    w.add_document(&mut random, doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(SortedNumericDocValuesField::new("value", 22));
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;
  let searcher = index_searcher::from_reader(r)?;

  assert_eq!(
    0,
    searcher.count(LongPoint::new_range_query("value", 17i64, 13i64)?)?
  );

  w.close(&mut random)?;
  Ok(())
}
#[test]
fn test_no_docs() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  w.add_document(&mut random, Document::new())?;

  let r = w.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    0,
    searcher.count(LongPoint::new_range_query("value", 17i64, 13i64)?)?
  );

  w.close(&mut random)?;
  Ok(())
}

#[test]
fn test_wrong_num_dims() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("value", [i64::MIN])?);
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;

  // Construct the searcher directly so this thread receives the validation error.
  let searcher = index_searcher::from_reader(r)?;

  let point = [[0u8; 8], [0u8; 8]];

  let err = searcher.count(BinaryPoint::new_range_query_multi_dim(
    "value",
    point.as_ref(),
    point.as_ref(),
  )?);

  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(LuceneErrorKind::IllegalArgument(msg)) = err.as_ref().map_err(LuceneError::kind) {
    assert_eq!(
      "field=\"value\" was indexed with numIndexDimensions=1 but this query has numDims=2",
      msg.message
    );
  }
  w.close(&mut random)?;
  Ok(())
}

#[test]
fn test_wrong_num_bytes() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("value", [i64::MIN])?);
    w.add_document(&mut random, doc)?;
  }

  let r = w.get_reader(&mut random)?;

  // Construct the searcher directly so this thread receives the validation error.
  let searcher = index_searcher::from_reader(r)?;

  let point = [[0u8; 10]];

  let err = searcher.count(BinaryPoint::new_range_query_multi_dim(
    "value",
    point.as_ref(),
    point.as_ref(),
  )?);

  assert!(matches!(
    err.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::IllegalArgument(_))
  ));
  if let Err(LuceneErrorKind::IllegalArgument(msg)) = err.as_ref().map_err(LuceneError::kind) {
    assert_eq!(
      "field=\"value\" was indexed with bytesPerDim=8 but this query has bytesPerDim=10",
      msg.message
    );
  }
  w.close(&mut random)?;
  Ok(())
}

#[test]
fn test_all_point_docs_were_deleted_and_then_merged_again() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  {
    let mut doc = Document::new();
    doc.add(StringField::from_string("id", "0", No)?);
    doc.add(LongPoint::new("value", [0i64])?);
    w.add_document(doc)?;
  }

  // Keep a live document in the segment so deleting id 0 cannot remove the entire segment.
  w.add_document(Document::new())?;
  w.commit()?;

  // Add another segment so the index invokes `BKDWriter::merge`.
  {
    let mut doc = Document::new();
    doc.add(StringField::from_string("id", "0", No)?);
    doc.add(LongPoint::new("value", [0i64])?);
    w.add_document(doc)?;
  }
  w.add_document(Document::new())?;

  w.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;
  w.force_merge(1)?;

  {
    let mut doc = Document::new();
    doc.add(StringField::from_string("id", "0", No)?);
    doc.add(LongPoint::new("value", [0i64])?);
    w.add_document(doc)?;
  }
  w.add_document(Document::new())?;

  w.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;
  w.force_merge(1)?;

  w.close()?;
  Ok(())
}

fn get_codec() -> Codecs {
  TestUtil::get_default_codec().into()
}

#[test]
fn test_exact_points() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  {
    let mut doc = Document::new();
    doc.add(LongPoint::new("long", [5i64])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(IntPoint::new("int", [42i32])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(FloatPoint::new("float", [2.0f32])?);
    w.add_document(doc)?;
  }

  {
    let mut doc = Document::new();
    doc.add(DoublePoint::new("double", [1.0f64])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(1, searcher.count(IntPoint::new_exact_query("int", 42i32)?)?);
  assert_eq!(0, searcher.count(IntPoint::new_exact_query("int", 41i32)?)?);

  assert_eq!(
    1,
    searcher.count(LongPoint::new_exact_query("long", 5i64)?)?
  );
  assert_eq!(
    0,
    searcher.count(LongPoint::new_exact_query("long", -1i64)?)?
  );

  assert_eq!(
    1,
    searcher.count(FloatPoint::new_exact_query("float", 2.0f32)?)?
  );
  assert_eq!(
    0,
    searcher.count(FloatPoint::new_exact_query("float", 1.0f32)?)?
  );

  assert_eq!(
    1,
    searcher.count(DoublePoint::new_exact_query("double", 1.0f64)?)?
  );
  assert_eq!(
    0,
    searcher.count(DoublePoint::new_exact_query("double", 2.0f64)?)?
  );

  w.close()?;
  Ok(())
}
#[test]
fn test_to_string() -> Result<()> {
  // ints
  assert_eq!(
    "field:[1 TO 2]",
    IntPoint::new_range_query("field", 1i32, 2i32)?.to_string("")?
  );
  assert_eq!(
    "field:[-2 TO 1]",
    IntPoint::new_range_query("field", -2i32, 1i32)?.to_string("")?
  );

  // longs
  assert_eq!(
    "field:[1099511627776 TO 2199023255552]",
    LongPoint::new_range_query("field", 1i64 << 40, 1i64 << 41)?.to_string("")?
  );
  assert_eq!(
    "field:[-5 TO 6]",
    LongPoint::new_range_query("field", -5i64, 6i64)?.to_string("")?
  );

  // floats
  assert_eq!(
    "field:[1.3 TO 2.5]",
    FloatPoint::new_range_query("field", 1.3f32, 2.5f32)?.to_string("")?
  );
  assert_eq!(
    "field:[-2.9 TO 1]",
    FloatPoint::new_range_query("field", -2.9f32, 1.0f32)?.to_string("")?
  );

  // doubles
  assert_eq!(
    "field:[1.3 TO 2.5]",
    DoublePoint::new_range_query("field", 1.3f64, 2.5f64)?.to_string("")?
  );
  assert_eq!(
    "field:[-2.9 TO 1.0]",
    DoublePoint::new_range_query("field", -2.9f64, 1.0f64)?.to_string("")?
  );

  // n-dimensional double
  assert_eq!(
    "field:[1.3 TO 2.5],[-2.9 TO 1.0]",
    DoublePoint::new_range_query_n("field", [1.3f64, -2.9f64], [2.5f64, 1.0f64])?.to_string("")?
  );

  Ok(())
}
fn to_array(values_set: &std::collections::HashSet<i32>) -> Vec<i32> {
  values_set.iter().copied().collect()
}

fn random_int_value<R>(random: &mut R, min: Option<i32>, max: Option<i32>) -> i32
where
  R: Rng + ?Sized,
{
  if let (Some(min), Some(max)) = (min, max) {
    TestUtil::next_int(random, min, max)
  } else {
    random.random()
  }
}

#[test]
fn test_random_point_in_set_query() -> Result<()> {
  let mut random = random();
  let use_narrow_range = random.random_bool(0.5);
  let (value_min, value_max, num_values) = if use_narrow_range {
    let gap = random.random_range(0..100);
    let value_min = random.random_range(0..i32::MAX - gap);
    let value_max = value_min + gap;
    let num_values = TestUtil::next_usize(&mut random, 1, (gap + 1) as usize);
    (Some(value_min), Some(value_max), num_values)
  } else {
    (None, None, TestUtil::next_usize(&mut random, 1, 100))
  };

  let mut values_set = std::collections::HashSet::new();
  while values_set.len() < num_values {
    values_set.insert(random_int_value(&mut random, value_min, value_max));
  }
  let values = to_array(&values_set);
  let num_docs = TestUtil::next_usize(&mut random, 1, 10000);

  let dir = if num_docs > 100000 {
    new_fs_directory(
      &mut random,
      create_temp_dir_with_prefix("TestPointQueries")?,
    )?
  } else {
    new_directory_shared(&mut random)?
  };

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let mut doc_values = vec![0i32; num_docs];
  for doc_value in doc_values.iter_mut() {
    let x = values[random.random_range(0..values.len())];
    let mut doc = Document::new();
    doc.add(IntPoint::new("int", [x])?);
    *doc_value = x;
    w.add_document(&mut random, doc)?;
  }

  if random.random_bool(0.5) {
    w.force_merge(&mut random, 1)?;
  }
  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, r.clone(), false)?;

  let num_threads = TestUtil::next_usize(&mut random, 2, 5);
  let iters = at_least(&mut random, 100);
  let failed = AtomicBool::new(false);
  let starting_gun = Arc::new(Barrier::new(num_threads + 1));

  thread::scope(|scope| -> Result<()> {
    let mut handles = Vec::with_capacity(num_threads);

    for _ in 0..num_threads {
      let failed = &failed;
      let values = &values;
      let doc_values = &doc_values;
      let searcher = &searcher;
      let starting_gun = starting_gun.clone();
      let seed = random.next_u64();

      handles.push(scope.spawn(move || -> Result<()> {
        let mut random = random_from_seed(seed);
        starting_gun.wait();

        for _ in 0..iters {
          if failed.load(Ordering::SeqCst) {
            break;
          }

          let num_valid_values_to_query = random.random_range(0..values.len());

          let mut values_to_query = std::collections::HashSet::new();
          while values_to_query.len() < num_valid_values_to_query {
            values_to_query.insert(values[random.random_range(0..values.len())]);
          }

          let num_extra_values_to_query = random.random_range(0..20);
          while values_to_query.len() < num_valid_values_to_query + num_extra_values_to_query {
            values_to_query.insert(random.random());
          }

          let expected_count = doc_values
            .iter()
            .filter(|value| values_to_query.contains(value))
            .count() as i32;

          let actual_count = IntPoint::new_set_query("int", to_array(&values_to_query))
            .and_then(|query| searcher.count(query))
            .inspect_err(|_| failed.store(true, Ordering::SeqCst))?;
          assert_eq!(expected_count, actual_count);
        }

        Ok(())
      }));
    }

    starting_gun.wait();

    for handle in handles {
      handle.join().map_err(|_| {
        LuceneError::illegal_state("test_random_point_in_set_query query thread panicked")
      })??;
    }

    Ok(())
  })?;

  Ok(())
}
// TODO: Consider adding a multidimensional set query constructor to the point types if needed
// outside these tests.
fn new_multi_dim_int_set_query(field: &str, num_dims: usize, values_in: &[i32]) -> Result<Query> {
  if !values_in.len().is_multiple_of(num_dims) {
    return Err(LuceneError::illegal_argument(format!(
      "incongruent number of values: valuesIn.length={} but numDims={}",
      values_in.len(),
      num_dims
    )));
  }

  // Pack each group of coordinates into one point.
  let mut packed_values = Vec::with_capacity(values_in.len() / num_dims);
  for i in 0..values_in.len() / num_dims {
    let mut packed_value = vec![0u8; num_dims * std::mem::size_of::<i32>()];
    for dim in 0..num_dims {
      IntPoint::encode_dimension(
        values_in[i * num_dims + dim],
        &mut packed_value,
        dim * std::mem::size_of::<i32>(),
      );
    }
    packed_values.push(packed_value);
  }

  // Supply the packed points in byte order.
  packed_values.sort();

  Ok(
    PointInSetQuery::new(
      field.to_string(),
      num_dims,
      std::mem::size_of::<i32>(),
      MultiDimIntSetBytesRefIterator::new(packed_values),
      MultiDimIntPointInSetQuery::new(num_dims),
    )?
    .into(),
  )
}

#[test]
fn test_basic_multi_dim_point_in_set_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(IntPoint::new("int", [17, 42])?);
  w.add_document(doc)?;
  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    0,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[17, 41])?)?
  );
  assert_eq!(
    1,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[17, 42])?)?
  );
  assert_eq!(
    1,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[-7, -7, 17, 42])?)?
  );
  assert_eq!(
    1,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[17, 42, -14, -14])?)?
  );

  w.close()?;
  Ok(())
}

#[test]
fn test_basic_multi_value_multi_dim_point_in_set_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(IntPoint::new("int", [17, 42])?);
  doc.add(IntPoint::new("int", [34, 79])?);
  w.add_document(doc)?;
  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    0,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[17, 41])?)?
  );
  assert_eq!(
    1,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[17, 42])?)?
  );
  assert_eq!(
    1,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[17, 42, 34, 79])?)?
  );
  assert_eq!(
    1,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[-7, -7, 17, 42])?)?
  );
  assert_eq!(
    1,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[-7, -7, 34, 79])?)?
  );
  assert_eq!(
    1,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[17, 42, -14, -14])?)?
  );

  assert_eq!(
    "int:{-14,-14 17,42}",
    new_multi_dim_int_set_query("int", 2, &[17, 42, -14, -14])?.to_string("")?
  );

  w.close()?;
  Ok(())
}

#[test]
fn test_many_equal_values_multi_dim_point_in_set_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut zero_count = 0;
  for _ in 0..10_000 {
    let x = random.random_range(0..2);
    if x == 0 {
      zero_count += 1;
    }
    let mut doc = Document::new();
    doc.add(IntPoint::new("int", [x, x])?);
    w.add_document(doc)?;
  }
  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    zero_count,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[0, 0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[1, 1])?)?
  );
  assert_eq!(
    0,
    searcher.count(new_multi_dim_int_set_query("int", 2, &[2, 2])?)?
  );

  w.close()?;
  Ok(())
}

#[test]
fn test_invalid_multi_dim_point_in_set_query() -> Result<()> {
  let expected = new_multi_dim_int_set_query("int", 2, &[3, 4, 5]).unwrap_err();
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert_eq!(
    "incongruent number of values: valuesIn.length=3 but numDims=2",
    expected.to_string()
  );
  Ok(())
}

#[test]
fn test_basic_point_in_set_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(IntPoint::new("int", [17])?);
  doc.add(LongPoint::new("long", [17i64])?);
  doc.add(FloatPoint::new("float", [17.0f32])?);
  doc.add(DoublePoint::new("double", [17.0f64])?);
  doc.add(BinaryPoint::new("bytes", [[0, 17]])?);
  w.add_document(doc)?;

  let mut doc = Document::new();
  doc.add(IntPoint::new("int", [42])?);
  doc.add(LongPoint::new("long", [42i64])?);
  doc.add(FloatPoint::new("float", [42.0f32])?);
  doc.add(DoublePoint::new("double", [42.0f64])?);
  doc.add(BinaryPoint::new("bytes", [[0, 42]])?);
  w.add_document(doc)?;

  let mut doc = Document::new();
  doc.add(IntPoint::new("int", [97])?);
  doc.add(LongPoint::new("long", [97i64])?);
  doc.add(FloatPoint::new("float", [97.0f32])?);
  doc.add(DoublePoint::new("double", [97.0f64])?);
  doc.add(BinaryPoint::new("bytes", [[0, 97]])?);
  w.add_document(doc)?;

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(0, searcher.count(IntPoint::new_set_query("int", [16])?)?);
  assert_eq!(1, searcher.count(IntPoint::new_set_query("int", [17])?)?);
  assert_eq!(
    3,
    searcher.count(IntPoint::new_set_query("int", [17, 97, 42])?)?
  );
  assert_eq!(
    3,
    searcher.count(IntPoint::new_set_query("int", [-7, 17, 42, 97])?)?
  );
  assert_eq!(
    3,
    searcher.count(IntPoint::new_set_query("int", [17, 20, 42, 97])?)?
  );
  assert_eq!(
    3,
    searcher.count(IntPoint::new_set_query("int", [17, 105, 42, 97])?)?
  );

  assert_eq!(
    0,
    searcher.count(LongPoint::new_set_query("long", [16i64])?)?
  );
  assert_eq!(
    1,
    searcher.count(LongPoint::new_set_query("long", [17i64])?)?
  );
  assert_eq!(
    3,
    searcher.count(LongPoint::new_set_query("long", [17i64, 97, 42])?)?
  );
  assert_eq!(
    3,
    searcher.count(LongPoint::new_set_query("long", [-7i64, 17, 42, 97])?)?
  );
  assert_eq!(
    3,
    searcher.count(LongPoint::new_set_query("long", [17i64, 20, 42, 97])?)?
  );
  assert_eq!(
    3,
    searcher.count(LongPoint::new_set_query("long", [17i64, 105, 42, 97])?)?
  );

  assert_eq!(
    0,
    searcher.count(FloatPoint::new_set_query("float", [16.0f32])?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_set_query("float", [17.0f32])?)?
  );
  assert_eq!(
    3,
    searcher.count(FloatPoint::new_set_query("float", [17.0f32, 97.0, 42.0])?)?
  );
  assert_eq!(
    3,
    searcher.count(FloatPoint::new_set_query(
      "float",
      [-7.0f32, 17.0, 42.0, 97.0]
    )?)?
  );
  assert_eq!(
    3,
    searcher.count(FloatPoint::new_set_query(
      "float",
      [17.0f32, 20.0, 42.0, 97.0]
    )?)?
  );
  assert_eq!(
    3,
    searcher.count(FloatPoint::new_set_query(
      "float",
      [17.0f32, 105.0, 42.0, 97.0]
    )?)?
  );

  assert_eq!(
    0,
    searcher.count(DoublePoint::new_set_query("double", [16.0f64])?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_set_query("double", [17.0f64])?)?
  );
  assert_eq!(
    3,
    searcher.count(DoublePoint::new_set_query("double", [17.0f64, 97.0, 42.0])?)?
  );
  assert_eq!(
    3,
    searcher.count(DoublePoint::new_set_query(
      "double",
      [-7.0f64, 17.0, 42.0, 97.0]
    )?)?
  );
  assert_eq!(
    3,
    searcher.count(DoublePoint::new_set_query(
      "double",
      [17.0f64, 20.0, 42.0, 97.0]
    )?)?
  );
  assert_eq!(
    3,
    searcher.count(DoublePoint::new_set_query(
      "double",
      [17.0f64, 105.0, 42.0, 97.0]
    )?)?
  );

  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_set_query("bytes", [[0, 16]])?)?
  );
  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_set_query("bytes", [[0, 17]])?)?
  );
  assert_eq!(
    3,
    searcher.count(BinaryPoint::new_set_query(
      "bytes",
      [[0, 17], [0, 97], [0, 42]]
    )?)?
  );
  assert_eq!(
    3,
    searcher.count(BinaryPoint::new_set_query(
      "bytes",
      [[0, (-7i8) as u8], [0, 17], [0, 42], [0, 97]]
    )?)?
  );
  assert_eq!(
    3,
    searcher.count(BinaryPoint::new_set_query(
      "bytes",
      [[0, 17], [0, 20], [0, 42], [0, 97]]
    )?)?
  );
  assert_eq!(
    3,
    searcher.count(BinaryPoint::new_set_query(
      "bytes",
      [[0, 17], [0, 105], [0, 42], [0, 97]]
    )?)?
  );

  w.close()?;
  Ok(())
}

#[test]
/// Arrays and vectors of primitive point values should produce equal set queries.
fn test_point_int_set_boxed() -> Result<()> {
  assert_eq!(
    IntPoint::new_set_query("foo", [1, 2, 3])?,
    IntPoint::new_set_query("foo", vec![1, 2, 3])?
  );
  assert_eq!(
    FloatPoint::new_set_query("foo", [1.0f32, 2.0, 3.0])?,
    FloatPoint::new_set_query("foo", vec![1.0f32, 2.0, 3.0])?
  );
  assert_eq!(
    LongPoint::new_set_query("foo", [1i64, 2, 3])?,
    LongPoint::new_set_query("foo", vec![1i64, 2, 3])?
  );
  assert_eq!(
    DoublePoint::new_set_query("foo", [1.0f64, 2.0, 3.0])?,
    DoublePoint::new_set_query("foo", vec![1.0f64, 2.0, 3.0])?
  );
  Ok(())
}

#[test]
fn test_basic_multi_valued_point_in_set_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(IntPoint::new("int", [17])?);
  doc.add(IntPoint::new("int", [42])?);
  doc.add(LongPoint::new("long", [17i64])?);
  doc.add(LongPoint::new("long", [42i64])?);
  doc.add(FloatPoint::new("float", [17.0f32])?);
  doc.add(FloatPoint::new("float", [42.0f32])?);
  doc.add(DoublePoint::new("double", [17.0f64])?);
  doc.add(DoublePoint::new("double", [42.0f64])?);
  doc.add(BinaryPoint::new("bytes", [[0, 17]])?);
  doc.add(BinaryPoint::new("bytes", [[0, 42]])?);
  w.add_document(doc)?;

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;
  assert_eq!(0, searcher.count(IntPoint::new_set_query("int", [16])?)?);
  assert_eq!(1, searcher.count(IntPoint::new_set_query("int", [17])?)?);
  assert_eq!(
    1,
    searcher.count(IntPoint::new_set_query("int", [17, 97, 42])?)?
  );
  assert_eq!(
    1,
    searcher.count(IntPoint::new_set_query("int", [-7, 17, 42, 97])?)?
  );
  assert_eq!(
    0,
    searcher.count(IntPoint::new_set_query("int", [16, 20, 41, 97])?)?
  );

  assert_eq!(
    0,
    searcher.count(LongPoint::new_set_query("long", [16i64])?)?
  );
  assert_eq!(
    1,
    searcher.count(LongPoint::new_set_query("long", [17i64])?)?
  );
  assert_eq!(
    1,
    searcher.count(LongPoint::new_set_query("long", [17i64, 97, 42])?)?
  );
  assert_eq!(
    1,
    searcher.count(LongPoint::new_set_query("long", [-7i64, 17, 42, 97])?)?
  );
  assert_eq!(
    0,
    searcher.count(LongPoint::new_set_query("long", [16i64, 20, 41, 97])?)?
  );

  assert_eq!(
    0,
    searcher.count(FloatPoint::new_set_query("float", [16.0f32])?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_set_query("float", [17.0f32])?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_set_query("float", [17.0f32, 97.0, 42.0])?)?
  );
  assert_eq!(
    1,
    searcher.count(FloatPoint::new_set_query(
      "float",
      [-7.0f32, 17.0, 42.0, 97.0]
    )?)?
  );
  assert_eq!(
    0,
    searcher.count(FloatPoint::new_set_query(
      "float",
      [16.0f32, 20.0, 41.0, 97.0]
    )?)?
  );

  assert_eq!(
    0,
    searcher.count(DoublePoint::new_set_query("double", [16.0f64])?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_set_query("double", [17.0f64])?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_set_query("double", [17.0f64, 97.0, 42.0])?)?
  );
  assert_eq!(
    1,
    searcher.count(DoublePoint::new_set_query(
      "double",
      [-7.0f64, 17.0, 42.0, 97.0]
    )?)?
  );
  assert_eq!(
    0,
    searcher.count(DoublePoint::new_set_query(
      "double",
      [16.0f64, 20.0, 41.0, 97.0]
    )?)?
  );

  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_set_query("bytes", [[0, 16]])?)?
  );
  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_set_query("bytes", [[0, 17]])?)?
  );
  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_set_query(
      "bytes",
      [[0, 17], [0, 97], [0, 42]]
    )?)?
  );
  assert_eq!(
    1,
    searcher.count(BinaryPoint::new_set_query(
      "bytes",
      [[0, (-7i8) as u8], [0, 17], [0, 42], [0, 97]]
    )?)?
  );
  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_set_query(
      "bytes",
      [[0, 16], [0, 20], [0, 41], [0, 97]]
    )?)?
  );

  w.close()?;
  Ok(())
}

#[test]
fn test_empty_point_in_set_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc = Document::new();
  doc.add(IntPoint::new("int", [17])?);
  doc.add(LongPoint::new("long", [17i64])?);
  doc.add(FloatPoint::new("float", [17.0f32])?);
  doc.add(DoublePoint::new("double", [17.0f64])?);
  doc.add(BinaryPoint::new("bytes", [[0, 17]])?);
  w.add_document(doc)?;

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;
  assert_eq!(
    0,
    searcher.count(IntPoint::new_set_query("int", Vec::<i32>::new())?)?
  );
  assert_eq!(
    0,
    searcher.count(LongPoint::new_set_query("long", Vec::<i64>::new())?)?
  );
  assert_eq!(
    0,
    searcher.count(FloatPoint::new_set_query("float", Vec::<f32>::new())?)?
  );
  assert_eq!(
    0,
    searcher.count(DoublePoint::new_set_query("double", Vec::<f64>::new())?)?
  );
  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_set_query("bytes", Vec::<Vec<u8>>::new())?)?
  );

  w.close()?;
  Ok(())
}

#[test]
fn test_point_in_set_query_many_equal_values() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut zero_count = 0;
  for _ in 0..10_000 {
    let x: i32 = random.random_range(0..2);
    if x == 0 {
      zero_count += 1;
    }
    let mut doc = Document::new();
    doc.add(IntPoint::new("int", [x])?);
    doc.add(LongPoint::new("long", [x as i64])?);
    doc.add(FloatPoint::new("float", [x as f32])?);
    doc.add(DoublePoint::new("double", [x as f64])?);
    doc.add(BinaryPoint::new("bytes", [[x as u8]])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;
  assert_eq!(
    zero_count,
    searcher.count(IntPoint::new_set_query("int", [0])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(IntPoint::new_set_query("int", [0, -7])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(IntPoint::new_set_query("int", [7, 0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(IntPoint::new_set_query("int", [1])?)?
  );
  assert_eq!(0, searcher.count(IntPoint::new_set_query("int", [2])?)?);

  assert_eq!(
    zero_count,
    searcher.count(LongPoint::new_set_query("long", [0i64])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(LongPoint::new_set_query("long", [0i64, -7])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(LongPoint::new_set_query("long", [7i64, 0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(LongPoint::new_set_query("long", [1i64])?)?
  );
  assert_eq!(
    0,
    searcher.count(LongPoint::new_set_query("long", [2i64])?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(FloatPoint::new_set_query("float", [0.0f32])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(FloatPoint::new_set_query("float", [0.0f32, -7.0])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(FloatPoint::new_set_query("float", [7.0f32, 0.0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(FloatPoint::new_set_query("float", [1.0f32])?)?
  );
  assert_eq!(
    0,
    searcher.count(FloatPoint::new_set_query("float", [2.0f32])?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(DoublePoint::new_set_query("double", [0.0f64])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(DoublePoint::new_set_query("double", [0.0f64, -7.0])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(DoublePoint::new_set_query("double", [7.0f64, 0.0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(DoublePoint::new_set_query("double", [1.0f64])?)?
  );
  assert_eq!(
    0,
    searcher.count(DoublePoint::new_set_query("double", [2.0f64])?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(BinaryPoint::new_set_query("bytes", [[0]])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(BinaryPoint::new_set_query("bytes", [[0], [(-7i8) as u8]])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(BinaryPoint::new_set_query("bytes", [[7], [0]])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(BinaryPoint::new_set_query("bytes", [[1]])?)?
  );
  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_set_query("bytes", [[2]])?)?
  );

  w.close()?;
  Ok(())
}
#[test]
fn test_point_range_query_many_equal_values() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let cardinality: i32 = random.random_range(2..20);

  let mut zero_count = 0;
  let mut one_count = 0;

  for _ in 0..10_000 {
    let x: i32 = random.random_range(0..cardinality);
    if x == 0 {
      zero_count += 1;
    } else if x == 1 {
      one_count += 1;
    }

    let mut doc = Document::new();
    doc.add(IntPoint::new("int", [x])?);
    doc.add(LongPoint::new("long", [x as i64])?);
    doc.add(FloatPoint::new("float", [x as f32])?);
    doc.add(DoublePoint::new("double", [x as f64])?);
    doc.add(BinaryPoint::new("bytes", [[x as u8]])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;

  assert_eq!(
    zero_count,
    searcher.count(IntPoint::new_range_query("int", 0, 0)?)?
  );
  assert_eq!(
    one_count,
    searcher.count(IntPoint::new_range_query("int", 1, 1)?)?
  );
  assert_eq!(
    zero_count + one_count,
    searcher.count(IntPoint::new_range_query("int", 0, 1)?)?
  );
  assert_eq!(
    10_000 - zero_count - one_count,
    searcher.count(IntPoint::new_range_query("int", 2, cardinality)?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(LongPoint::new_range_query("long", 0i64, 0i64)?)?
  );
  assert_eq!(
    one_count,
    searcher.count(LongPoint::new_range_query("long", 1i64, 1i64)?)?
  );
  assert_eq!(
    zero_count + one_count,
    searcher.count(LongPoint::new_range_query("long", 0i64, 1i64)?)?
  );
  assert_eq!(
    10_000 - zero_count - one_count,
    searcher.count(LongPoint::new_range_query(
      "long",
      2i64,
      cardinality as i64
    )?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(FloatPoint::new_range_query("float", 0.0f32, 0.0f32)?)?
  );
  assert_eq!(
    one_count,
    searcher.count(FloatPoint::new_range_query("float", 1.0f32, 1.0f32)?)?
  );
  assert_eq!(
    zero_count + one_count,
    searcher.count(FloatPoint::new_range_query("float", 0.0f32, 1.0f32)?)?
  );
  assert_eq!(
    10_000 - zero_count - one_count,
    searcher.count(FloatPoint::new_range_query(
      "float",
      2.0f32,
      cardinality as f32
    )?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(DoublePoint::new_range_query("double", 0.0f64, 0.0f64)?)?
  );
  assert_eq!(
    one_count,
    searcher.count(DoublePoint::new_range_query("double", 1.0f64, 1.0f64)?)?
  );
  assert_eq!(
    zero_count + one_count,
    searcher.count(DoublePoint::new_range_query("double", 0.0f64, 1.0f64)?)?
  );
  assert_eq!(
    10_000 - zero_count - one_count,
    searcher.count(DoublePoint::new_range_query(
      "double",
      2.0f64,
      cardinality as f64
    )?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(BinaryPoint::new_range_query("bytes", vec![0u8], vec![0u8])?)?
  );
  assert_eq!(
    one_count,
    searcher.count(BinaryPoint::new_range_query("bytes", vec![1u8], vec![1u8])?)?
  );
  assert_eq!(
    zero_count + one_count,
    searcher.count(BinaryPoint::new_range_query("bytes", vec![0u8], vec![1u8])?)?
  );
  assert_eq!(
    10_000 - zero_count - one_count,
    searcher.count(BinaryPoint::new_range_query(
      "bytes",
      vec![2u8],
      vec![cardinality as u8]
    )?)?
  );

  w.close()?;
  Ok(())
}

#[test]
fn test_point_in_set_query_many_equal_values_with_big_gap() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut zero_count = 0;
  for _ in 0..10_000 {
    let x: i32 = 200 * random.random_range(0..2);
    if x == 0 {
      zero_count += 1;
    }
    let mut doc = Document::new();
    doc.add(IntPoint::new("int", [x])?);
    doc.add(LongPoint::new("long", [x as i64])?);
    doc.add(FloatPoint::new("float", [x as f32])?);
    doc.add(DoublePoint::new("double", [x as f64])?);
    doc.add(BinaryPoint::new("bytes", [[x as u8]])?);
    w.add_document(doc)?;
  }

  let r = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher_with_wrap(&mut random, r, false)?;
  assert_eq!(
    zero_count,
    searcher.count(IntPoint::new_set_query("int", [0])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(IntPoint::new_set_query("int", [0, -7])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(IntPoint::new_set_query("int", [7, 0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(IntPoint::new_set_query("int", [200])?)?
  );
  assert_eq!(0, searcher.count(IntPoint::new_set_query("int", [2])?)?);

  assert_eq!(
    zero_count,
    searcher.count(LongPoint::new_set_query("long", [0i64])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(LongPoint::new_set_query("long", [0i64, -7])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(LongPoint::new_set_query("long", [7i64, 0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(LongPoint::new_set_query("long", [200i64])?)?
  );
  assert_eq!(
    0,
    searcher.count(LongPoint::new_set_query("long", [2i64])?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(FloatPoint::new_set_query("float", [0.0f32])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(FloatPoint::new_set_query("float", [0.0f32, -7.0])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(FloatPoint::new_set_query("float", [7.0f32, 0.0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(FloatPoint::new_set_query("float", [200.0f32])?)?
  );
  assert_eq!(
    0,
    searcher.count(FloatPoint::new_set_query("float", [2.0f32])?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(DoublePoint::new_set_query("double", [0.0f64])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(DoublePoint::new_set_query("double", [0.0f64, -7.0])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(DoublePoint::new_set_query("double", [7.0f64, 0.0])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(DoublePoint::new_set_query("double", [200.0f64])?)?
  );
  assert_eq!(
    0,
    searcher.count(DoublePoint::new_set_query("double", [2.0f64])?)?
  );

  assert_eq!(
    zero_count,
    searcher.count(BinaryPoint::new_set_query("bytes", [[0]])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(BinaryPoint::new_set_query("bytes", [[0], [(-7i8) as u8]])?)?
  );
  assert_eq!(
    zero_count,
    searcher.count(BinaryPoint::new_set_query("bytes", [[7], [0]])?)?
  );
  assert_eq!(
    10_000 - zero_count,
    searcher.count(BinaryPoint::new_set_query("bytes", [[200]])?)?
  );
  assert_eq!(
    0,
    searcher.count(BinaryPoint::new_set_query("bytes", [[2]])?)?
  );

  w.close()?;
  Ok(())
}

#[test]
fn test_invalid_point_in_set_query() -> Result<()> {
  let err = PointInSetQuery::new(
    "foo".to_string(),
    3,
    4,
    WrongLengthIter::default(),
    DefaultPointInSetQuery,
  )
  .unwrap_err();
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  if let LuceneErrorKind::IllegalArgument(msg) = err.kind() {
    assert_eq!(
      "packed point length should be 12 but got 3; field=\"foo\" numDims=3 bytesPerDim=4",
      msg.message
    );
  }
  Ok(())
}

#[test]
fn test_invalid_point_in_set_binary_query() -> Result<()> {
  // different-length byte arrays: len 1 and len 0
  let err = BinaryPoint::new_set_query("bytes", [vec![2u8], vec![]]).unwrap_err();
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  if let LuceneErrorKind::IllegalArgument(msg) = err.kind() {
    assert_eq!(
      "all byte[] must be the same length, but saw 1 and 0",
      msg.message
    );
  }
  Ok(())
}

#[test]
fn test_point_in_set_query_to_string() -> Result<()> {
  // int
  assert_eq!(
    "int:{-42 18}",
    IntPoint::new_set_query("int", [-42, 18])?.to_string("")?
  );
  // long
  assert_eq!(
    "long:{-42 18}",
    LongPoint::new_set_query("long", [-42i64, 18i64])?.to_string("")?
  );
  // float
  assert_eq!(
    "float:{-42.0 18.0}",
    FloatPoint::new_set_query("float", [-42.0f32, 18.0f32])?.to_string("")?
  );
  // double
  assert_eq!(
    "double:{-42.0 18.0}",
    DoublePoint::new_set_query("double", [-42.0f64, 18.0f64])?.to_string("")?
  );
  // binary
  assert_eq!(
    "bytes:{[12] [2a]}",
    BinaryPoint::new_set_query("bytes", [[42u8], [18u8]])?.to_string("")?
  );
  Ok(())
}

#[test]
fn test_point_in_set_query_get_packed_points() -> Result<()> {
  let mut random = random();
  let num_values: usize = TestUtil::next_usize(&mut random, 1, 32);
  let mut values = Vec::with_capacity(num_values);
  for i in 0..num_values {
    values.push(vec![i as u8]);
  }

  let query = match BinaryPoint::new_set_query("field", &values)? {
    Query::PointInSet(q) => q,
    _ => panic!("expected PointInSetQuery"),
  };
  let packed_points = query.get_packed_points()?;
  assert_eq!(num_values, packed_points.len());

  let mut iterator = packed_points.iter();
  for expected in &values {
    assert_eq!(Some(expected), iterator.next());
  }
  assert_eq!(None, iterator.next());
  assert_eq!(0, iterator.len());
  Ok(())
}
#[test]
fn test_range_optimizes_if_all_points_match() -> Result<()> {
  let mut random = random();
  let num_dims: usize = TestUtil::next_usize(&mut random, 1, 3);

  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;

  // index a single document with an N-dim point
  let mut value = Vec::with_capacity(num_dims);
  for _ in 0..num_dims {
    value.push(TestUtil::next_int(&mut random, 1, 10));
  }

  {
    let mut doc = Document::new();
    doc.add(IntPoint::new("point", &value)?);
    w.add_document(&mut random, doc)?;
  }

  let query = {
    let reader = w.get_reader(&mut random)?;
    let mut searcher = index_searcher::from_reader(reader)?;
    searcher.set_query_cache(None);

    let mut lower = Vec::with_capacity(num_dims);
    let mut upper = Vec::with_capacity(num_dims);
    #[allow(clippy::needless_range_loop)]
    for i in 0..num_dims {
      lower.push(value[i] - random.random_range(0..1));
      upper.push(value[i] + random.random_range(0..1));
    }

    let query = IntPoint::new_range_query_n("point", &lower, &upper)?;
    let weight = searcher.create_weight(query.clone(), CompleteNoScores, 1.0)?;
    let leaf = &searcher.get_leaf_contexts()?[0];
    let mut supplier = weight.scorer_supplier(leaf, &searcher)?.unwrap();
    let _scorer = supplier.get(i64::MAX, leaf, &searcher)?;
    // PointAll constructs the AllDISI scorer.
    assert!(matches!(supplier.inner, SupplierNode::PointAll(_)));
    query
  };
  // when not all docs have a value, optimization should not apply
  w.add_document(&mut random, Document::new())?;
  w.force_merge(&mut random, 1)?;

  let reader = w.get_reader(&mut random)?;
  let mut searcher = index_searcher::from_reader(reader)?;
  searcher.set_query_cache(None);

  let weight = searcher.create_weight(query, CompleteNoScores, 1.0)?;
  let leaf = &searcher.get_leaf_contexts()?[0];
  let mut supplier = weight.scorer_supplier(leaf, &searcher)?.unwrap();
  let _scorer = supplier.get(i64::MAX, leaf, &searcher)?;
  // Missing points rule out the shortcut that matches the entire leaf.
  assert!(!matches!(supplier.inner, SupplierNode::PointAll(_)));

  w.close(&mut random)?;
  Ok(())
}
#[test]
fn test_point_range_weight_count() -> Result<()> {
  // the optimization for Weight::count kicks in only when the number of dimensions is 1
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;

  let num_points: usize = random.random_range(1..10);
  let mut points = vec![0i32; num_points];

  let num_queries: usize = random.random_range(1..10);
  let mut lower_bound = vec![0i32; num_queries];
  let mut upper_bound = vec![0i32; num_queries];
  let mut expected_count = vec![0i32; num_queries];

  // generate random queries
  for i in 0..num_queries {
    lower_bound[i] = random.random_range(1..10);
    // Allow malformed ranges where `upper_bound[i] < lower_bound[i]`.
    upper_bound[i] = random.random_range(1..10);
  }

  // generate random 1D points
  #[allow(clippy::needless_range_loop)]
  for i in 0..num_points {
    points[i] = random.random_range(1..10);
    if random.random_bool(0.5) {
      // the doc may have at-most 1 point
      let mut doc = Document::new();
      doc.add(IntPoint::new("point", [points[i]])?);
      w.add_document(&mut random, doc)?;

      for j in 0..num_queries {
        // calculate the number of points that lie within the query range
        if lower_bound[j] <= points[i] && points[i] <= upper_bound[j] {
          expected_count[j] += 1;
        }
      }
    }
  }

  w.commit(&mut random)?;
  w.force_merge(&mut random, 1)?;

  let reader = w.get_reader(&mut random)?;
  let searcher = index_searcher::from_reader(reader)?;

  // we need at least 1 leaf in the segment
  if !searcher.get_leaf_contexts()?.is_empty() {
    let leaf = &searcher.get_leaf_contexts()?[0];
    #[allow(clippy::needless_range_loop)]
    for i in 0..num_queries {
      let query = IntPoint::new_range_query("point", lower_bound[i], upper_bound[i])?;
      let weight = searcher.create_weight(query, CompleteNoScores, 1.0)?;
      assert_eq!(expected_count[i], weight.count(leaf, &searcher)?);
    }
  }
  w.close(&mut random)?;
  Ok(())
}
#[test]
fn test_point_range_equals() -> Result<()> {
  let q1 = IntPoint::new_range_query("a", 0i32, 1000i32)?;
  let q2 = IntPoint::new_range_query("a", 0i32, 1000i32)?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, IntPoint::new_range_query("a", 1i32, 1000i32)?);
  assert_ne!(q1, IntPoint::new_range_query("b", 0i32, 1000i32)?);

  let q1 = LongPoint::new_range_query("a", 0i64, 1000i64)?;
  let q2 = LongPoint::new_range_query("a", 0i64, 1000i64)?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, LongPoint::new_range_query("a", 1i64, 1000i64)?);

  let q1 = FloatPoint::new_range_query("a", 0.0f32, 1000.0f32)?;
  let q2 = FloatPoint::new_range_query("a", 0.0f32, 1000.0f32)?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, FloatPoint::new_range_query("a", 1.0f32, 1000.0f32)?);

  let q1 = DoublePoint::new_range_query("a", 0.0f64, 1000.0f64)?;
  let q2 = DoublePoint::new_range_query("a", 0.0f64, 1000.0f64)?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, DoublePoint::new_range_query("a", 1.0f64, 1000.0f64)?);

  let zeros = [0u8; 5];
  let ones = [0xffu8; 5];

  let q1 = BinaryPoint::new_range_query_multi_dim(
    "a",
    std::slice::from_ref(&zeros),
    std::slice::from_ref(&ones),
  )?;
  let q2 = BinaryPoint::new_range_query_multi_dim(
    "a",
    std::slice::from_ref(&zeros),
    std::slice::from_ref(&ones),
  )?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );

  let mut other = ones;
  other[2] = 5;
  assert_ne!(
    q1,
    BinaryPoint::new_range_query_multi_dim("a", [zeros], [other],)?
  );

  Ok(())
}
#[test]
fn test_point_exact_equals() -> Result<()> {
  let q1 = IntPoint::new_exact_query("a", 1000i32)?;
  let q2 = IntPoint::new_exact_query("a", 1000i32)?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, IntPoint::new_exact_query("a", 1i32)?);
  assert_ne!(q1, IntPoint::new_exact_query("b", 1000i32)?);

  let q1 = LongPoint::new_exact_query("a", 1000i64)?;
  let q2 = LongPoint::new_exact_query("a", 1000i64)?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, LongPoint::new_exact_query("a", 1i64)?);

  assert_eq!(q1.get_lower_point(), q2.get_lower_point());
  assert_eq!(q1.get_upper_point(), q2.get_upper_point());

  let q1 = FloatPoint::new_exact_query("a", 1000.0f32)?;
  let q2 = FloatPoint::new_exact_query("a", 1000.0f32)?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, FloatPoint::new_exact_query("a", 1.0f32)?);

  assert_eq!(q1.get_lower_point(), q2.get_lower_point());
  assert_eq!(q1.get_upper_point(), q2.get_upper_point());

  let q1 = DoublePoint::new_exact_query("a", 1000.0f64)?;
  let q2 = DoublePoint::new_exact_query("a", 1000.0f64)?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, DoublePoint::new_exact_query("a", 1.0f64)?);

  assert_eq!(q1.get_lower_point(), q2.get_lower_point());
  assert_eq!(q1.get_upper_point(), q2.get_upper_point());

  let ones = vec![0xffu8; 5];
  let q1 = BinaryPoint::new_exact_query("a", ones.clone())?;
  let q2 = BinaryPoint::new_exact_query("a", ones.clone())?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );

  let mut other = ones;
  other[2] = 5;
  assert_ne!(q1, BinaryPoint::new_exact_query("a", other)?);
  assert_eq!(q1.get_lower_point(), q2.get_lower_point());
  assert_eq!(q1.get_upper_point(), q2.get_upper_point());

  Ok(())
}
#[test]
fn test_point_in_set_equals() -> Result<()> {
  // int
  let q1 = IntPoint::new_set_query("a", [0, 1000, 17])?;
  let q2 = IntPoint::new_set_query("a", [17, 0, 1000])?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, IntPoint::new_set_query("a", [1, 17, 1000])?);
  assert_ne!(q1, IntPoint::new_set_query("b", [0, 1000, 17])?);

  // long
  let q1 = LongPoint::new_set_query("a", [0i64, 1000, 17])?;
  let q2 = LongPoint::new_set_query("a", [17i64, 0, 1000])?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, LongPoint::new_set_query("a", [1i64, 17, 1000])?);

  // float
  let q1 = FloatPoint::new_set_query("a", [0.0f32, 1000.0, 17.0])?;
  let q2 = FloatPoint::new_set_query("a", [17.0f32, 0.0, 1000.0])?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, FloatPoint::new_set_query("a", [1.0f32, 17.0, 1000.0])?);

  // double
  let q1 = DoublePoint::new_set_query("a", [0.0f64, 1000.0, 17.0])?;
  let q2 = DoublePoint::new_set_query("a", [17.0f64, 0.0, 1000.0])?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  assert_ne!(q1, DoublePoint::new_set_query("a", [1.0f64, 17.0, 1000.0])?);

  // binary
  let zeros = vec![0u8; 5];
  let ones = vec![0xffu8; 5];
  let q1 = BinaryPoint::new_set_query("a", [&zeros, &ones])?;
  let q2 = BinaryPoint::new_set_query("a", [&zeros, &ones])?;
  assert_eq!(q1, q2);
  assert_eq!(
    CoreHelper::calculate_hash(&q1),
    CoreHelper::calculate_hash(&q2)
  );
  let mut other = ones;
  other[2] = 5;
  assert_ne!(q1, BinaryPoint::new_set_query("a", [zeros, other])?);

  Ok(())
}
#[test]
fn test_invalid_point_length() -> Result<()> {
  let lower = vec![0u8; 4];
  let upper = vec![0u8; 8];

  let err = PointRangeQuery::new(
    "field".to_string(),
    lower,
    upper,
    1,
    PointRangeQueryBaseImpl,
  )
  .unwrap_err();

  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  if let LuceneErrorKind::IllegalArgument(msg) = err.kind() {
    assert_eq!(
      "lower_point has length=4 but upper_point has different length=8",
      msg.message
    );
  }

  Ok(())
}

#[test]
fn test_next_up() -> Result<()> {
  assert_eq!(
    CoreHelper::compare_f64(0.0, DoublePoint::next_up(-0.0)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f64(BitUtil::F64_MIN_VALUE, DoublePoint::next_up(0.0)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f64(f64::INFINITY, DoublePoint::next_up(f64::MAX)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f64(f64::INFINITY, DoublePoint::next_up(f64::INFINITY)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f64(-f64::MAX, DoublePoint::next_up(f64::NEG_INFINITY)),
    std::cmp::Ordering::Equal
  );

  assert_eq!(
    CoreHelper::compare_f32(0.0, FloatPoint::next_up(-0.0)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f32(BitUtil::F32_MIN_VALUE, FloatPoint::next_up(0.0)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f32(f32::INFINITY, FloatPoint::next_up(f32::MAX)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f32(f32::INFINITY, FloatPoint::next_up(f32::INFINITY)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f32(-f32::MAX, FloatPoint::next_up(f32::NEG_INFINITY)),
    std::cmp::Ordering::Equal
  );

  Ok(())
}

#[test]
fn test_next_down() -> Result<()> {
  assert_eq!(
    CoreHelper::compare_f64(-0.0, DoublePoint::next_down(0.0)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f64(-BitUtil::F64_MIN_VALUE, DoublePoint::next_down(-0.0)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f64(f64::NEG_INFINITY, DoublePoint::next_down(-f64::MAX)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f64(f64::NEG_INFINITY, DoublePoint::next_down(f64::NEG_INFINITY)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f64(f64::MAX, DoublePoint::next_down(f64::INFINITY)),
    std::cmp::Ordering::Equal
  );

  assert_eq!(
    CoreHelper::compare_f32(-0.0, FloatPoint::next_down(0.0)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f32(-BitUtil::F32_MIN_VALUE, FloatPoint::next_down(-0.0)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f32(f32::NEG_INFINITY, FloatPoint::next_down(-f32::MAX)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f32(f32::NEG_INFINITY, FloatPoint::next_down(f32::NEG_INFINITY)),
    std::cmp::Ordering::Equal
  );
  assert_eq!(
    CoreHelper::compare_f32(f32::MAX, FloatPoint::next_down(f32::INFINITY)),
    std::cmp::Ordering::Equal
  );

  Ok(())
}
#[cfg(feature = "nightly")]
#[test]
#[ignore = "nightly"]
fn test_inverse_point_range() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let w = IndexWriter::new(dir.clone(), new_index_writer_config(&mut random)?)?;

  let num_dims = random.random_range(1..=3);
  // Build enough points for multiple BKD leaves inside a single segment.
  let num_docs = at_least(
    &mut random,
    (10 * BKDConfig::DEFAULT_MAX_POINTS_IN_LEAF_NODE) as i32,
  );

  for i in 0..num_docs {
    let mut doc = Document::new();
    let values = vec![i; num_dims];
    doc.add(IntPoint::new("f", values.as_slice())?);
    w.add_document(doc)?;
  }

  w.force_merge(1)?;

  let reader = directory_reader::open_from_writer(&w)?;
  w.close()?;

  let searcher = new_searcher_with_reader(reader)?;

  let mut low = vec![0i32; num_dims];
  let mut high = vec![0i32; num_dims];

  high.fill(num_docs - 2);
  assert_eq!(
    (high[0] - low[0] + 1),
    searcher.count(IntPoint::new_range_query_n("f", &low, &high)?)?
  );

  low.fill(1);
  assert_eq!(
    (high[0] - low[0] + 1),
    searcher.count(IntPoint::new_range_query_n("f", &low, &high)?)?
  );

  high.fill(num_docs - 1);
  assert_eq!(
    (high[0] - low[0] + 1),
    searcher.count(IntPoint::new_range_query_n("f", &low, &high)?)?
  );

  low.fill((BKDConfig::DEFAULT_MAX_POINTS_IN_LEAF_NODE + 1) as i32);
  assert_eq!(
    (high[0] - low[0] + 1),
    searcher.count(IntPoint::new_range_query_n("f", &low, &high)?)?
  );

  high.fill(num_docs - BKDConfig::DEFAULT_MAX_POINTS_IN_LEAF_NODE as i32);
  assert_eq!(
    (high[0] - low[0] + 1),
    searcher.count(IntPoint::new_range_query_n("f", &low, &high)?)?
  );

  Ok(())
}

#[test]
fn test_range_query_skips_non_matching_segments() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  let w = IndexWriter::new(dir.clone(), new_index_writer_config(&mut random)?)?;

  {
    let mut doc = Document::new();
    doc.add(IntPoint::new("field", [2i32])?);
    doc.add(IntPoint::new("field2d", [1i32, 3i32])?);
    w.add_document(doc)?;
  }

  let reader = directory_reader::open_from_writer(&w)?;
  let searcher = new_searcher(&mut random, reader)?;

  let query = IntPoint::new_range_query("field", 0i32, 1i32)?;
  let weight = searcher.create_weight(searcher.rewrite(query)?, CompleteNoScores, 1.0)?;
  assert!(
    weight
      .scorer_supplier(&searcher.get_leaf_contexts()?[0], &searcher)?
      .is_none()
  );

  let query = IntPoint::new_range_query("field", 3i32, 4i32)?;
  let weight = searcher.create_weight(searcher.rewrite(query)?, CompleteNoScores, 1.0)?;
  assert!(
    weight
      .scorer_supplier(&searcher.get_leaf_contexts()?[0], &searcher)?
      .is_none()
  );

  let query = IntPoint::new_range_query_n("field2d", [0i32, 0i32], [2i32, 2i32])?;
  let weight = searcher.create_weight(searcher.rewrite(query)?, CompleteNoScores, 1.0)?;
  assert!(
    weight
      .scorer_supplier(&searcher.get_leaf_contexts()?[0], &searcher)?
      .is_none()
  );

  let query = IntPoint::new_range_query_n("field2d", [2i32, 2i32], [4i32, 4i32])?;
  let weight = searcher.create_weight(searcher.rewrite(query)?, CompleteNoScores, 1.0)?;
  assert!(
    weight
      .scorer_supplier(&searcher.get_leaf_contexts()?[0], &searcher)?
      .is_none()
  );

  w.close()?;
  Ok(())
}
/// Yields three-byte values to test `PointInSetQuery` validation. With `num_dims = 3`
/// and `bytes_per_dim = 4`, a packed point must contain 12 bytes.
#[derive(Default)]
struct WrongLengthIter {
  value: BytesRef<Vec<u8>>,
}

impl BytesRefIterator for WrongLengthIter {
  type Value<'a>
    = Cow<'a, BytesRef<Vec<u8>>>
  where
    Self: 'a;

  fn next(&mut self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    self.value.bytes = vec![0u8; 3];
    self.value.offset = 0;
    self.value.length = 3;
    Ok(Some(Cow::Borrowed(&self.value)))
  }
}

struct MultiDimIntSetBytesRefIterator {
  packed_values: Vec<Vec<u8>>,
  upto: usize,
  value: BytesRef<Vec<u8>>,
}

impl MultiDimIntSetBytesRefIterator {
  fn new(packed_values: Vec<Vec<u8>>) -> Self {
    Self {
      packed_values,
      upto: 0,
      value: BytesRef::default(),
    }
  }
}

impl BytesRefIterator for MultiDimIntSetBytesRefIterator {
  type Value<'a>
    = Cow<'a, BytesRef<Vec<u8>>>
  where
    Self: 'a;

  fn next(&mut self) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    if self.upto >= self.packed_values.len() {
      return Ok(None);
    }
    self.value.bytes = std::mem::take(&mut self.packed_values[self.upto]);
    self.value.offset = 0;
    self.value.length = self.value.bytes.len();
    self.upto += 1;
    Ok(Some(Cow::Borrowed(&self.value)))
  }
}

use crate::core::search::weight::Weight;
