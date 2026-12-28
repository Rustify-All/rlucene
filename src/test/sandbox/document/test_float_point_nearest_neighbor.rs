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
use crate::core::document::float_point::FloatPoint;
use crate::core::document::lat_lon_point::LatLonPoint;
use crate::core::document::stored_field::StoredField;
use crate::core::document::string_field::StringField;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::point_values::MAX_INDEX_DIMENSIONS;
use crate::core::index::serial_merge_scheduler::SerialMergeScheduler;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::search::score_doc::ScoreDocLike;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::store::directory::Directory;
use crate::core::util::CoreHelper;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::sandbox::document::float_point_nearest_neighbor::{
  FloatPointNearestNeighbor, NearestHit,
};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, at_least_usize, create_temp_dir_with_prefix, new_directory_shared, new_fs_directory,
  new_index_writer_config, new_log_merge_policy, new_searcher_with_wrap, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use crate::test_framework::f64_equals;
use rand::{Rng, RngExt};

#[allow(dead_code)]
struct TestFloatPointNearestNeighbor; // for quick search

#[test]
fn test_nearest_neighbor_with_deleted_docs() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let iwc = get_index_writer_config(&mut random)?;
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut doc = Document::new();
  doc.add(FloatPoint::new("point", [40.0, 50.0])?);
  doc.add(StringField::from_string("id", "0", Store::Yes)?);
  w.add_document(&mut random, doc)?;

  let mut doc = Document::new();
  doc.add(FloatPoint::new("point", [45.0, 55.0])?);
  doc.add(StringField::from_string("id", "1", Store::Yes)?);
  w.add_document(&mut random, doc)?;

  let r = w.get_reader(&mut random)?;
  // Can't wrap because we require Lucene60PointsFormat directly but e.g. ParallelReader wraps
  // with its own points impl:
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  let hits = FloatPointNearestNeighbor::nearest(&s, "point", 1, [40.0, 50.0])?;
  let hit = hits.score_docs()[0].as_field().unwrap();
  assert_eq!(
    "0",
    s.get_index_reader()
      .stored_fields()?
      .document(hit.doc())?
      .get_field("id")
      .unwrap()
      .string_value()?
      .unwrap()
      .as_ref()
  );
  s.get_index_reader().close()?;

  w.delete_documents_with_terms(&mut random, vec![Term::from_text("id", "0")])?;
  let r = w.get_reader(&mut random)?;
  // Can't wrap because we require Lucene60PointsFormat directly but e.g. ParallelReader wraps
  // with its own points impl:
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  let hits = LatLonPoint::nearest(&s, "point", 40.0, 50.0, 1)?;
  let hit = hits.score_docs()[0].as_field().unwrap();
  assert_eq!(
    "1",
    s.get_index_reader()
      .stored_fields()?
      .document(hit.doc())?
      .get_field("id")
      .unwrap()
      .string_value()?
      .unwrap()
      .as_ref()
  );
  s.get_index_reader().close()?;
  w.close(&mut random)?;
  dir.close()?;
  Ok(())
}

#[test]
fn test_nearest_neighbor_with_all_deleted_docs() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let iwc = get_index_writer_config(&mut random)?;
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut doc = Document::new();
  doc.add(FloatPoint::new("point", [40.0, 50.0])?);
  doc.add(StringField::from_string("id", "0", Store::Yes)?);
  w.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FloatPoint::new("point", [45.0, 55.0])?);
  doc.add(StringField::from_string("id", "1", Store::Yes)?);
  w.add_document(&mut random, doc)?;

  let r = w.get_reader(&mut random)?;
  // Can't wrap because we require Lucene60PointsFormat directly but e.g. ParallelReader wraps
  // with its own points impl:
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  let hits = FloatPointNearestNeighbor::nearest(&s, "point", 1, [40.0, 50.0])?;
  let hit = hits.score_docs()[0].as_field().unwrap();
  assert_eq!(
    "0",
    s.get_index_reader()
      .stored_fields()?
      .document(hit.doc())?
      .get_field("id")
      .unwrap()
      .string_value()?
      .unwrap()
      .as_ref()
  );
  s.get_index_reader().close()?;

  w.delete_documents_with_terms(&mut random, vec![Term::from_text("id", "0")])?;
  w.delete_documents_with_terms(&mut random, vec![Term::from_text("id", "1")])?;
  let r = w.get_reader(&mut random)?;
  // Can't wrap because we require Lucene60PointsFormat directly but e.g. ParallelReader wraps
  // with its own points impl:
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  assert_eq!(
    0,
    FloatPointNearestNeighbor::nearest(&s, "point", 1, [40.0, 50.0])?
      .score_docs()
      .len()
  );
  s.get_index_reader().close()?;
  w.close(&mut random)?;
  dir.close()?;
  Ok(())
}

#[test]
fn test_tie_break_by_doc_id() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = IndexWriter::new(dir.clone(), get_index_writer_config(&mut random)?)?;
  let mut doc = Document::new();
  doc.add(FloatPoint::new("point", [40.0, 50.0])?);
  doc.add(StringField::from_string("id", "0", Store::Yes)?);
  w.add_document(doc)?;
  let mut doc = Document::new();
  doc.add(FloatPoint::new("point", [40.0, 50.0])?);
  doc.add(StringField::from_string("id", "1", Store::Yes)?);
  w.add_document(doc)?;

  let r = directory_reader::open_from_writer(&w)?;
  // Can't wrap because we require Lucene60PointsFormat directly but e.g. ParallelReader wraps
  // with its own points impl:
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  let hits = FloatPointNearestNeighbor::nearest(&s, "point", 2, [45.0, 50.0])?;
  assert_eq!(
    "0",
    s.get_index_reader()
      .stored_fields()?
      .document(hits.score_docs()[0].doc())?
      .get_field("id")
      .unwrap()
      .string_value()?
      .unwrap()
      .as_ref()
  );
  assert_eq!(
    "1",
    s.get_index_reader()
      .stored_fields()?
      .document(hits.score_docs()[1].doc())?
      .get_field("id")
      .unwrap()
      .string_value()?
      .unwrap()
      .as_ref()
  );

  s.get_index_reader().close()?;
  w.close()?;
  dir.close()?;
  Ok(())
}

#[test]
fn test_nearest_neighbor_with_no_docs() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let iwc = get_index_writer_config(&mut random)?;
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let r = w.get_reader(&mut random)?;
  // Can't wrap because we require Lucene60PointsFormat directly but e.g. ParallelReader wraps
  // with its own points impl:
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  assert_eq!(
    0,
    FloatPointNearestNeighbor::nearest(&s, "point", 1, [40.0, 50.0])?
      .score_docs()
      .len()
  );
  s.get_index_reader().close()?;
  w.close(&mut random)?;
  dir.close()?;
  Ok(())
}

#[test]
fn test_nearest_neighbor_random() -> Result<()> {
  let mut random = random();
  let num_points = at_least_usize(&mut random, 5000);
  let dir = if num_points > 100_000 {
    new_fs_directory(
      &mut random,
      create_temp_dir_with_prefix("TestFloatPointNearestNeighbor")?,
    )?
  } else {
    new_directory_shared(&mut random)?
  };
  let mut iwc = get_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  iwc.set_merge_scheduler(SerialMergeScheduler::new());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let dims = TestUtil::next_usize(&mut random, 1, MAX_INDEX_DIMENSIONS);
  let mut values = vec![vec![0.0f32; dims]; num_points];
  for (id, point) in values.iter_mut().enumerate() {
    for value in point.iter_mut() {
      let mut f = f32::NAN;
      while f.is_nan() {
        f = f32::from_bits(random.random());
      }
      *value = f;
    }
    let mut doc = Document::new();
    doc.add(FloatPoint::new("point", point.as_slice())?);
    doc.add(StoredField::from_i32("id", id as i32)?);
    w.add_document(&mut random, doc)?;
  }

  if random.random_bool(0.5) {
    w.force_merge(&mut random, 1)?;
  }

  let r = w.get_reader(&mut random)?;
  if cfg!(feature = "test_log_verbose") {
    println!("TEST: reader={r}");
  }
  // Can't wrap because we require Lucene60PointsFormat directly but e.g. ParallelReader wraps
  // with its own points impl:
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  let iters = at_least(&mut random, 100);
  for iter in 0..iters {
    if cfg!(feature = "test_log_verbose") {
      println!("\nTEST: iter={iter}");
    }
    let mut origin = vec![0.0f32; dims];
    for value in &mut origin {
      let mut f = f32::NAN;
      while f.is_nan() {
        f = f32::from_bits(random.random());
      }
      *value = f;
    }

    // Dumb brute force search to get the expected result:
    let mut expected_hits = Vec::with_capacity(num_points);
    for (id, point) in values.iter().enumerate() {
      expected_hits.push(NearestHit {
        distance_squared: euclidean_distance_squared(&origin, point),
        doc_id: id as i32,
      });
    }
    expected_hits.sort_by(|a, b| {
      CoreHelper::compare_f64(a.distance_squared, b.distance_squared)
        .then_with(|| a.doc_id.cmp(&b.doc_id)) // tie break by smaller id
    });

    let top_k = TestUtil::next_usize(&mut random, 1, num_points);
    if cfg!(feature = "test_log_verbose") {
      println!("\nhits for origin={origin:?}");
    }

    let hits = FloatPointNearestNeighbor::nearest(&s, "point", top_k as i32, &origin)?;
    let hits = hits.score_docs();
    assert_eq!(top_k, hits.len(), "fewer than expected hits: ");

    if cfg!(feature = "test_log_verbose") {
      for i in 0..top_k {
        let expected = &expected_hits[i];
        let actual = hits[i].as_field().unwrap();
        let actual_doc = s
          .get_index_reader()
          .stored_fields()?
          .document(actual.doc())?;
        println!("hit {i}");
        println!(
          "  expected id={}  {:?}  distance={}  distanceSquared={}",
          expected.doc_id,
          values[expected.doc_id as usize],
          expected.distance_squared.sqrt() as f32,
          expected.distance_squared
        );
        println!(
          "  actual id={} distance={}",
          actual_doc.get_field("id").unwrap(),
          actual.fields[0].as_f32().unwrap()
        );
      }
    }

    for i in 0..top_k {
      let expected = &expected_hits[i];
      let actual = hits[i].as_field().unwrap();
      assert_eq!(expected.doc_id, actual.doc(), "hit {i}:");
      assert!(
        f64_equals(
          f64::from(expected.distance_squared.sqrt() as f32),
          f64::from(*actual.fields[0].as_f32().unwrap()),
          0.000001,
        ),
        "hit {i}:"
      );
    }
  }

  s.get_index_reader().close()?;
  w.close(&mut random)?;
  dir.close()?;
  Ok(())
}

fn euclidean_distance_squared(a: &[f32], b: &[f32]) -> f64 {
  let mut sum_of_squared_differences = 0.0;
  for d in 0..a.len() {
    let diff = f64::from(a[d]) - f64::from(b[d]);
    sum_of_squared_differences += diff * diff;
  }
  sum_of_squared_differences
}

fn get_index_writer_config<D, R>(random: &mut R) -> Result<IndexWriterConfig<D>>
where
  D: Directory,
  R: Rng + ?Sized,
{
  let mut iwc = new_index_writer_config(random)?;
  iwc.set_codec(TestUtil::get_default_codec());
  Ok(iwc)
}
