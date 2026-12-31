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

use crate::core::codecs::codec::{self, Codecs};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::geo::polygon::Polygon;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::multi_doc_values::MultiDocValues;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::point_values::{IntersectVisitor, PointValues, Relation};
use crate::core::index::reader_util::ReaderUtil;
use crate::core::index::term::Term;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::query::QueryBase;
use crate::core::store::directory::DirEnum;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::bits::Bits;
use crate::core::util::close::CloseableRef;
use crate::core::util::doc_id_set_builder::DocIdSetBuilder;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use crate::core::util::number::{format_java_float, java_sin_cos};
use crate::core::util::numeric_utils::NumericUtils;
use crate::spatial3d::geo_3d_point::Geo3DPoint;
use crate::spatial3d::geo_3d_util::Geo3DUtil;
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::geo_area::{CONTAINS, DISJOINT, GeoArea, OVERLAPS, WITHIN};
use crate::spatial3d::geom::geo_area_factory::GeoAreaFactory;
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_circle_factory::GeoCircleFactory;
use crate::spatial3d::geom::geo_path_factory::GeoPathFactory;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon::GeoPolygon;
use crate::spatial3d::geom::geo_polygon_factory::GeoPolygonFactory;
use crate::spatial3d::geom::geo_shape::GeoShape;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::plane::Plane;
use crate::spatial3d::geom::planet_model::{CLARKE_1866, PlanetModel, SPHERE, WGS84};
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::sided_plane::SidedPlane;
use crate::spatial3d::geom::standard_objects::GeoMembershipShapeEnum;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use crate::spatial3d::geom::xyz_solid_factory::XYZSolidFactory;
use crate::spatial3d::point_in_geo_3d_shape_query::PointInGeo3DShapeQuery;
use crate::spatial3d::point_in_shape_intersect_visitor::PointInShapeIntersectVisitor;
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::fixed_bit_set_collector::FixedBitSetCollector;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, at_least_usize, create_temp_dir_with_prefix, new_directory_shared, new_fs_directory,
  new_index_writer_config, new_searcher, new_searcher_with_wrap, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use crate::test_framework::f64_equals;
use rand::{Rng, RngExt};
use std::cell::Cell as State;
use std::collections::HashSet;
use std::f64::consts::PI;
use std::fmt::{self, Display, Formatter};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Exercise indexed points on all three built-in planet models.
#[allow(dead_code)] // for quick search
struct TestGeo3DPoint;

fn random_planet_model<R: Rng + ?Sized>(random: &mut R) -> Arc<PlanetModel> {
  Arc::clone([&WGS84, &CLARKE_1866, &SPHERE][random.random_range(0..3)])
}

fn get_codec() -> Codecs {
  // Only Lucene84 would randomize the points writer's leaf size and sort buffer.
  // None of the available codecs has that name.
  codec::get_default()
}

/// Index one location and find it with a one-degree circle.
#[test]
fn test_basic() -> Result<()> {
  let mut random = random();
  let dir = get_directory(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_codec(get_codec());
  let w = IndexWriter::new(dir.clone(), iwc)?;
  let mut doc = Document::new();
  let planet_model = random_planet_model(&mut random);
  doc.add(Geo3DPoint::new_with_planet_model(
    "field",
    planet_model.clone(),
    50.7345267,
    -97.5303555,
  )?);
  w.add_document(doc)?;
  let r = Arc::new(directory_reader::open_from_writer(&w)?);
  // Leave the reader unwrapped so the query sees the underlying BKD points format.
  let s = new_searcher_with_wrap(&mut random, r.clone(), false)?;
  assert_eq!(
    1,
    s.search(
      Geo3DPoint::new_shape_query(
        "field",
        GeoCircleFactory::make_geo_circle(
          planet_model,
          to_radians(50.0),
          to_radians(-97.0),
          PI / 180.0
        )?
      )?,
      1
    )?
    .total_hits
    .value()
  );
  w.close()?;
  r.close()?;
  dir.close()
}

const fn to_radians(degrees: f64) -> f64 {
  degrees * Geo3DUtil::RADIANS_PER_DEGREE
}

/// One inclusive cell of a simulated BKD tree. Parent links retain the split history.
struct Cell {
  parent: Option<Rc<Cell>>,
  cell_id: usize,
  x_min_enc: i32,
  x_max_enc: i32,
  y_min_enc: i32,
  y_max_enc: i32,
  z_min_enc: i32,
  z_max_enc: i32,
  split_count: i32,
  planet_model: Arc<PlanetModel>,
}

impl Cell {
  #[allow(clippy::too_many_arguments)]
  fn new(
    parent: Option<Rc<Cell>>,
    x_min_enc: i32,
    x_max_enc: i32,
    y_min_enc: i32,
    y_max_enc: i32,
    z_min_enc: i32,
    z_max_enc: i32,
    planet_model: Arc<PlanetModel>,
    split_count: i32,
  ) -> Self {
    static NEXT_CELL_ID: AtomicUsize = AtomicUsize::new(0);
    Self {
      parent,
      x_min_enc,
      x_max_enc,
      y_min_enc,
      y_max_enc,
      z_min_enc,
      z_max_enc,
      cell_id: NEXT_CELL_ID.fetch_add(1, Ordering::Relaxed),
      split_count,
      planet_model,
    }
  }

  /// Returns whether the quantized point lies in the cell, including all six bounds.
  fn contains(&self, point: &GeoPoint) -> Result<bool> {
    let doc_x = self.planet_model.encode_value(point.x)?;
    let doc_y = self.planet_model.encode_value(point.y)?;
    let doc_z = self.planet_model.encode_value(point.z)?;
    Ok(
      doc_x >= self.x_min_enc
        && doc_x <= self.x_max_enc
        && doc_y >= self.y_min_enc
        && doc_y <= self.y_max_enc
        && doc_z >= self.z_min_enc
        && doc_z <= self.z_max_enc,
    )
  }
}

impl Display for Cell {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(f, "cell={}", self.cell_id)?;
    if let Some(parent) = &self.parent {
      write!(f, " parentCellID={}", parent.cell_id)?;
    }
    write!(
      f,
      " x: {} TO {}, y: {} TO {}, z: {} TO {}, splits: {}",
      self.x_min_enc,
      self.x_max_enc,
      self.y_min_enc,
      self.y_max_enc,
      self.z_min_enc,
      self.z_max_enc,
      self.split_count
    )
  }
}

fn quantize(xyz_value: f64, planet_model: &PlanetModel) -> Result<f64> {
  Ok(planet_model.decode_value(planet_model.encode_value(xyz_value)?))
}

fn quantize_point(point: &GeoPoint, planet_model: &PlanetModel) -> Result<GeoPoint> {
  Ok(GeoPoint::from_xyz(
    quantize(point.x, planet_model)?,
    quantize(point.y, planet_model)?,
    quantize(point.z, planet_model)?,
  ))
}

/// Check that GeoArea.getRelationship and GeoShape.isWithin agree on which points match.
#[test]
fn test_geo_3d_relations() -> Result<()> {
  let mut random = random();
  let verbose = cfg!(feature = "test_log_verbose");
  let num_docs = at_least_usize(&mut random, 200);
  if verbose {
    println!("TEST: {num_docs} docs");
  }
  let mut docs = Vec::with_capacity(num_docs);
  let mut unquantized_docs = Vec::with_capacity(num_docs);
  let planet_model = &CLARKE_1866;
  for doc_id in 0..num_docs {
    unquantized_docs.push(GeoPoint::new(
      planet_model,
      to_radians(GeoTestUtil::next_latitude(&mut random)),
      to_radians(GeoTestUtil::next_longitude(&mut random)),
    )?);
    docs.push(quantize_point(&unquantized_docs[doc_id], planet_model)?);
    if verbose {
      println!(
        "  doc={doc_id}: {}; unquantized: {}",
        docs[doc_id], unquantized_docs[doc_id]
      );
    }
  }
  let iters = at_least(&mut random, 10);
  let recurse_depth = random.random_range(5..=15);
  for iter in 0..iters {
    let shape = random_shape(&mut random, planet_model)?;
    let mut log = String::new();
    if verbose {
      log.push_str(&format!("TEST: iter={iter} shape={shape}\n"));
    }
    let mut bounds = XYZBounds::new();
    shape.get_bounds(&mut bounds)?;
    // Start with the root cell that fully contains the shape.
    let root = Rc::new(Cell::new(
      None,
      encode_value_lenient(bounds.get_minimum_x().expect("minimum X"), planet_model)?,
      encode_value_lenient(bounds.get_maximum_x().expect("maximum X"), planet_model)?,
      encode_value_lenient(bounds.get_minimum_y().expect("minimum Y"), planet_model)?,
      encode_value_lenient(bounds.get_maximum_y().expect("maximum Y"), planet_model)?,
      encode_value_lenient(bounds.get_minimum_z().expect("minimum Z"), planet_model)?,
      encode_value_lenient(bounds.get_maximum_z().expect("maximum Z"), planet_model)?,
      Arc::clone(planet_model),
      0,
    ));
    if verbose {
      log.push_str(&format!("  root cell: {root}\n"));
    }
    // Verify that the root's XYZ bounds contain every point included by the shape.
    {
      let mut fail = false;
      for doc_id in 0..num_docs {
        if !root.contains(&docs[doc_id])? {
          let expected = shape.is_within_vector(&unquantized_docs[doc_id])?;
          if expected {
            log.push_str(&format!("    doc={doc_id} is contained by shape but is outside the returned XYZBounds\n      unquantized={}\n      quantized={}\n", unquantized_docs[doc_id],docs[doc_id]));
            fail = true;
          }
        }
      }
      if fail {
        log.push_str(&format!("  shape={shape}\n  bounds={bounds}\n"));
        print!("{log}");
        panic!("invalid bounds for shape={shape}");
      }
    }
    let mut queue = vec![root];
    let mut hits = HashSet::new();
    while let Some(cell) = queue.pop() {
      if verbose {
        log.push_str(&format!("  cycle: {cell} queue.size()={}\n", queue.len()));
      }
      if random.random_range(0..10) == 7 || cell.split_count > recurse_depth {
        if verbose {
          log.push_str("    leaf\n");
        }
        // At a leaf, check every document. Use the quantized point for the cell
        // and the original point for the shape.
        for doc_id in 0..num_docs {
          let point = &docs[doc_id];
          let mapped_point = &unquantized_docs[doc_id];
          let point_within_shape = shape.is_within_vector(point)?;
          let mapped_point_within_shape = shape.is_within_vector(mapped_point)?;
          if cell.contains(point)? {
            if mapped_point_within_shape {
              if verbose {
                log.push_str(&format!("    check doc={doc_id}: match!  Actual quantized point within: {point_within_shape}\n"));
              }
              hits.insert(doc_id);
            } else if verbose {
              log.push_str(&format!(
                "    check doc={doc_id}: no match.  Quantized point within: {point_within_shape}\n"
              ));
            }
          }
        }
      } else {
        let xyz_solid = GeoAreaFactory::make_geo_area_xyz(
          Arc::clone(planet_model),
          Geo3DUtil::decode_value_floor(cell.x_min_enc, planet_model),
          Geo3DUtil::decode_value_ceil(cell.x_max_enc, planet_model),
          Geo3DUtil::decode_value_floor(cell.y_min_enc, planet_model),
          Geo3DUtil::decode_value_ceil(cell.y_max_enc, planet_model),
          Geo3DUtil::decode_value_floor(cell.z_min_enc, planet_model),
          Geo3DUtil::decode_value_ceil(cell.z_max_enc, planet_model),
        )?;
        if verbose {
          log.push_str(&format!(
            "    minx={} maxx={} miny={} maxy={} minz={} maxz={}\n",
            format_java_float(Geo3DUtil::decode_value_floor(cell.x_min_enc, planet_model)),
            format_java_float(Geo3DUtil::decode_value_ceil(cell.x_max_enc, planet_model)),
            format_java_float(Geo3DUtil::decode_value_floor(cell.y_min_enc, planet_model)),
            format_java_float(Geo3DUtil::decode_value_ceil(cell.y_max_enc, planet_model)),
            format_java_float(Geo3DUtil::decode_value_floor(cell.z_min_enc, planet_model)),
            format_java_float(Geo3DUtil::decode_value_ceil(cell.z_max_enc, planet_model))
          ));
        }
        match xyz_solid.get_relationship(&shape)? {
          CONTAINS => {
            // The shape contains the whole cell. Add all its documents.
            if verbose {
              log.push_str("    GeoArea.CONTAINS: now addAll\n");
            }
            for (doc_id, doc) in docs.iter().enumerate() {
              if cell.contains(doc)? {
                if verbose {
                  log.push_str(&format!("    addAll doc={doc_id}\n"));
                }
                hits.insert(doc_id);
              }
            }
            continue;
          },
          OVERLAPS => {
            // The shapes overlap but neither contains the other.
            if verbose {
              log.push_str("    GeoArea.OVERLAPS: keep splitting\n");
            }
          },
          WITHIN => {
            // The cell contains the whole shape.
            if verbose {
              log.push_str("    GeoArea.WITHIN: keep splitting\n");
            }
          },
          DISJOINT => {
            // There is no overlap. Drop this cell without descending.
            if verbose {
              log.push_str("    GeoArea.DISJOINT: drop this cell\n");
              for (doc_id, doc) in docs.iter().enumerate() {
                if cell.contains(doc)? {
                  log.push_str(&format!("    skip doc={doc_id}\n"));
                }
              }
            }
            continue;
          },
          _ => panic!("unexpected relationship"),
        }
        // Randomly split the cell, including the split point in both halves.
        match random.random_range(0..3) {
          0 => {
            // Split on X.
            let split_value = random.random_range(cell.x_min_enc..=cell.x_max_enc);
            if verbose {
              log.push_str(&format!("    now split on x={split_value}\n"));
            }
            let cell1 = Rc::new(Cell::new(
              Some(Rc::clone(&cell)),
              cell.x_min_enc,
              split_value,
              cell.y_min_enc,
              cell.y_max_enc,
              cell.z_min_enc,
              cell.z_max_enc,
              Arc::clone(planet_model),
              cell.split_count + 1,
            ));
            let cell2 = Rc::new(Cell::new(
              Some(Rc::clone(&cell)),
              split_value,
              cell.x_max_enc,
              cell.y_min_enc,
              cell.y_max_enc,
              cell.z_min_enc,
              cell.z_max_enc,
              Arc::clone(planet_model),
              cell.split_count + 1,
            ));
            if verbose {
              log.push_str(&format!(
                "    split cell1: {cell1}\n    split cell2: {cell2}\n"
              ));
            }
            queue.push(cell1);
            queue.push(cell2);
          },
          1 => {
            // Split on Y.
            let split_value = random.random_range(cell.y_min_enc..=cell.y_max_enc);
            if verbose {
              log.push_str(&format!("    now split on y={split_value}\n"));
            }
            let cell1 = Rc::new(Cell::new(
              Some(Rc::clone(&cell)),
              cell.x_min_enc,
              cell.x_max_enc,
              cell.y_min_enc,
              split_value,
              cell.z_min_enc,
              cell.z_max_enc,
              Arc::clone(planet_model),
              cell.split_count + 1,
            ));
            let cell2 = Rc::new(Cell::new(
              Some(Rc::clone(&cell)),
              cell.x_min_enc,
              cell.x_max_enc,
              split_value,
              cell.y_max_enc,
              cell.z_min_enc,
              cell.z_max_enc,
              Arc::clone(planet_model),
              cell.split_count + 1,
            ));
            if verbose {
              log.push_str(&format!(
                "    split cell1: {cell1}\n    split cell2: {cell2}\n"
              ));
            }
            queue.push(cell1);
            queue.push(cell2);
          },
          _ => {
            // Split on Z.
            let split_value = random.random_range(cell.z_min_enc..=cell.z_max_enc);
            if verbose {
              log.push_str(&format!("    now split on z={split_value}\n"));
            }
            let cell1 = Rc::new(Cell::new(
              Some(Rc::clone(&cell)),
              cell.x_min_enc,
              cell.x_max_enc,
              cell.y_min_enc,
              cell.y_max_enc,
              cell.z_min_enc,
              split_value,
              Arc::clone(planet_model),
              cell.split_count + 1,
            ));
            let cell2 = Rc::new(Cell::new(
              Some(Rc::clone(&cell)),
              cell.x_min_enc,
              cell.x_max_enc,
              cell.y_min_enc,
              cell.y_max_enc,
              split_value,
              cell.z_max_enc,
              Arc::clone(planet_model),
              cell.split_count + 1,
            ));
            if verbose {
              log.push_str(&format!(
                "    split cell1: {cell1}\n    split cell2: {cell2}\n"
              ));
            }
            queue.push(cell1);
            queue.push(cell2);
          },
        }
      }
    }
    if verbose {
      log.push_str(&format!("  {} hits\n", hits.len()));
    }
    // Matching is complete. Verify every document against its unquantized point.
    let mut fail = false;
    for doc_id in 0..num_docs {
      let point = &docs[doc_id];
      let mapped_point = &unquantized_docs[doc_id];
      let expected = shape.is_within_vector(mapped_point)?;
      let actual = hits.contains(&doc_id);
      if actual != expected {
        if actual {
          log.push_str(&format!("doc={doc_id} should not have matched but did\n"));
        } else {
          log.push_str(&format!("doc={doc_id} should match but did not\n"));
        }
        log.push_str(&format!("  point={point}\n  mappedPoint={mapped_point}\n"));
        fail = true;
      }
    }
    if fail {
      print!("{log}");
      panic!("invalid hits for shape={shape}");
    }
  }
  Ok(())
}

/// Exercise the single-leaf case.
#[test]
fn test_random_tiny() -> Result<()> {
  do_test_random(10)
}

/// Query an index of at least one thousand points.
#[test]
fn test_random_medium() -> Result<()> {
  do_test_random(1000)
}

/// Exercise a larger index in nightly runs.
#[cfg(feature = "nightly")]
#[test]
#[ignore = "nightly"]
fn test_random_big() -> Result<()> {
  do_test_random(50000)
}

/// Mix missing values, duplicate locations and points sharing one coordinate.
fn do_test_random(count: usize) -> Result<()> {
  let mut random = random();
  let verbose = cfg!(feature = "test_log_verbose");
  let num_points = at_least_usize(&mut random, count);
  if verbose {
    eprintln!("TEST: numPoints={num_points}");
  }
  let mut lats = vec![0.0; num_points];
  let mut lons = vec![0.0; num_points];
  let mut have_real_doc = false;
  for doc_id in 0..num_points {
    let x = random.random_range(0..20);
    if x == 17 {
      // Some documents have no point.
      lats[doc_id] = f64::NAN;
      if verbose {
        eprintln!("  doc={doc_id} is missing");
      }
      continue;
    }
    if doc_id > 0 && x < 3 && have_real_doc {
      let old_doc_id = loop {
        let old = random.random_range(0..doc_id);
        if !lats[old].is_nan() {
          break old;
        }
      };
      if x == 0 {
        // Reuse only the latitude.
        lats[doc_id] = lats[old_doc_id];
        lons[doc_id] = GeoTestUtil::next_longitude(&mut random);
      } else if x == 1 {
        // Reuse only the longitude.
        lats[doc_id] = GeoTestUtil::next_latitude(&mut random);
        lons[doc_id] = lons[old_doc_id];
      } else {
        assert_eq!(2, x);
        // Reuse the entire point.
        lats[doc_id] = lats[old_doc_id];
        lons[doc_id] = lons[old_doc_id];
      }
      if verbose {
        eprintln!(
          "  doc={doc_id} lat={} lon={} (same {} as doc={old_doc_id})",
          format_java_float(lats[doc_id]),
          format_java_float(lons[doc_id]),
          ["lat", "lon", "lat/lon"][x]
        );
      }
    } else {
      lats[doc_id] = GeoTestUtil::next_latitude(&mut random);
      lons[doc_id] = GeoTestUtil::next_longitude(&mut random);
      have_real_doc = true;
      if verbose {
        eprintln!(
          "  doc={doc_id} lat={} lon={}",
          format_java_float(lats[doc_id]),
          format_java_float(lons[doc_id])
        );
      }
    }
  }
  let planet_model = random_planet_model(&mut random);
  verify(&mut random, &lats, &lons, &planet_model)
}

/// A clockwise outer ring must not produce a concave polygon.
#[test]
fn test_polygon_ordering() -> Result<()> {
  let lats = vec![
    51.204382859999996,
    50.89947531437482,
    50.8093624806861,
    50.8093624806861,
    50.89947531437482,
    51.204382859999996,
    51.51015366140113,
    51.59953838204167,
    51.59953838204167,
    51.51015366140113,
    51.204382859999996,
  ];
  let lons = vec![
    0.8747711978759765,
    0.6509219832137298,
    0.35960265165247807,
    0.10290284834752167,
    -0.18841648321373008,
    -0.41226569787597667,
    -0.18960465285650027,
    0.10285893781346236,
    0.35964656218653757,
    0.6521101528565002,
    0.8747711978759765,
  ];

  let q = Geo3DPoint::new_polygon_query(
    "point",
    random_planet_model(&mut random()),
    &[Polygon::new(lats, lons, vec![])?],
  )?;
  assert!(!q.to_string("")?.contains("GeoConcavePolygon"));
  Ok(())
}

/// Choose one of the five point query factories. Retry invalid generated shapes.
fn random_3d_query<R: Rng + ?Sized>(
  random: &mut R,
  field: &str,
  planet_model: &Arc<PlanetModel>,
) -> Result<PointInGeo3DShapeQuery> {
  loop {
    let shape_type = random.random_range(0..5);
    let result = match shape_type {
      4 => {
        // Large polygons.
        let is_clockwise = random.random::<f64>() < 0.5;
        (|| {
          let latitude = GeoTestUtil::next_latitude(random);
          let longitude = GeoTestUtil::next_longitude(random);
          let polygon = make_poly(
            random,
            planet_model,
            &GeoPoint::new(planet_model, to_radians(latitude), to_radians(longitude))?,
            is_clockwise,
            true,
          )?;
          Geo3DPoint::new_large_polygon_query(field, planet_model.clone(), &[polygon])
        })()
      },
      0 => {
        // Polygons.
        let is_clockwise = random.random::<f64>() < 0.5;
        (|| {
          let latitude = GeoTestUtil::next_latitude(random);
          let longitude = GeoTestUtil::next_longitude(random);
          let polygon = make_poly(
            random,
            planet_model,
            &GeoPoint::new(planet_model, to_radians(latitude), to_radians(longitude))?,
            is_clockwise,
            true,
          )?;
          Geo3DPoint::new_polygon_query(field, planet_model.clone(), &[polygon])
        })()
      },
      1 => {
        // Circles.
        let width_meters = random.random::<f64>() * PI * planet_model.get_mean_radius();
        Geo3DPoint::new_distance_query(
          field,
          planet_model.clone(),
          GeoTestUtil::next_latitude(random),
          GeoTestUtil::next_longitude(random),
          width_meters,
        )
      },
      2 => {
        // Rectangles.
        let r = GeoTestUtil::next_box(random)?;
        Geo3DPoint::new_box_query(
          field,
          planet_model.clone(),
          r.min_lat,
          r.max_lat,
          r.min_lon,
          r.max_lon,
        )
      },
      3 => {
        // Paths.
        // TODO: Generate more realistic paths.
        let point_count = random.random_range(0..5) + 1;
        let width = random.random::<f64>() * PI * 0.5 * planet_model.get_mean_radius();
        let mut latitudes = Vec::with_capacity(point_count);
        let mut longitudes = Vec::with_capacity(point_count);
        for _ in 0..point_count {
          latitudes.push(GeoTestUtil::next_latitude(random));
          longitudes.push(GeoTestUtil::next_longitude(random));
        }
        Geo3DPoint::new_path_query(field, &latitudes, &longitudes, width, planet_model.clone())
      },
      _ => return Err(LuceneError::illegal_state("Unexpected shape type")),
    };
    match result {
      // This random test cannot distinguish an invalid generated shape from an
      // incorrect rejection. Retry only when construction signals an invalid argument.
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      other => return other,
    }
  }
}

/// Generate shapes as in Geo3dRptTest.randomShape.
fn random_shape<R: Rng + ?Sized>(
  random: &mut R,
  planet_model: &Arc<PlanetModel>,
) -> Result<GeoMembershipShapeEnum> {
  loop {
    let shape_type = random.random_range(0..4);
    let result = match shape_type {
      0 => {
        // Polygons.
        let vertex_count = random.random_range(0..3) + 3;
        let mut geo_points = Vec::new();
        while geo_points.len() < vertex_count {
          let g_pt = GeoPoint::new(
            planet_model,
            to_radians(GeoTestUtil::next_latitude(random)),
            to_radians(GeoTestUtil::next_longitude(random)),
          )?;
          geo_points.push(g_pt);
        }
        match GeoPolygonFactory::make_geo_polygon(planet_model.clone(), geo_points) {
          // A degenerate polygon has no area. Try another shape.
          Ok(None) => continue,
          Ok(Some(shape)) => return Ok(shape.into()),
          Err(error) => Err(error),
        }
      },
      1 => {
        // Circles.
        let lat = to_radians(GeoTestUtil::next_latitude(random));
        let lon = to_radians(GeoTestUtil::next_longitude(random));
        let angle = random.random::<f64>() * PI / 2.0;
        // A very small angle can make the circle invalid. Retry below.
        GeoCircleFactory::make_geo_circle(planet_model.clone(), lat, lon, angle).map(Into::into)
      },
      2 => {
        // Rectangles.
        let mut lat0 = to_radians(GeoTestUtil::next_latitude(random));
        let mut lat1 = to_radians(GeoTestUtil::next_latitude(random));
        if lat1 < lat0 {
          std::mem::swap(&mut lat0, &mut lat1);
        }
        let mut lon0 = to_radians(GeoTestUtil::next_longitude(random));
        let mut lon1 = to_radians(GeoTestUtil::next_longitude(random));
        if lon1 < lon0 {
          std::mem::swap(&mut lon0, &mut lon1);
        }
        return GeoBBoxFactory::make_geo_bbox(planet_model.clone(), lat1, lat0, lon0, lon1)
          .map(Into::into);
      },
      3 => {
        // Paths.
        let point_count = random.random_range(0..5) + 1;
        let width = to_radians(f64::from(random.random_range(0..89) + 1));
        let mut points = Vec::with_capacity(point_count);
        for _ in 0..point_count {
          points.push(GeoPoint::new(
            planet_model,
            to_radians(GeoTestUtil::next_latitude(random)),
            to_radians(GeoTestUtil::next_longitude(random)),
          )?);
        }
        GeoPathFactory::make_geo_path(planet_model.clone(), width, points).map(Into::into)
      },
      _ => return Err(LuceneError::illegal_state("Unexpected shape type")),
    };
    match result {
      // Random polygons and paths can be invalid. This test cannot distinguish
      // an invalid shape from one that the factory rejected incorrectly.
      Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)) => continue,
      other => return other,
    }
  }
}

/// Index the quantized points and compare each query with an exhaustive scan.
fn verify<R: Rng + ?Sized>(
  random: &mut R,
  lats: &[f64],
  lons: &[f64],
  planet_model: &Arc<PlanetModel>,
) -> Result<()> {
  let mut iwc = new_index_writer_config(random)?;
  // Pre-quantize every latitude and longitude before indexing.
  let mut points = vec![None; lats.len()];
  let mut unquantized_points = vec![None; lats.len()];
  for i in 0..lats.len() {
    if !lats[i].is_nan() {
      let p = GeoPoint::new(planet_model, to_radians(lats[i]), to_radians(lons[i]))?;
      unquantized_points[i] = Some(p);
      points[i] = Some(quantize_point(
        unquantized_points[i].as_ref().expect("point"),
        planet_model,
      )?);
    }
  }
  // Avoid quadratic merge costs on large data sets.
  let mbd = iwc.get_max_buffered_docs();
  if mbd != -1 && mbd < (points.len() / 100) as i32 {
    iwc.set_max_buffered_docs((points.len() / 100) as i32);
  }
  iwc.set_codec(get_codec());
  let dir = if points.len() > 100000 {
    new_fs_directory(random, create_temp_dir_with_prefix("TestBKDTree")?)?
  } else {
    get_directory(random)?
  };
  let mut deleted = HashSet::new();
  // RandomIndexWriter is too slow for the large randomized cases.
  let w = IndexWriter::new(dir.clone(), iwc)?;
  for (id, point) in points.iter().enumerate() {
    let mut doc = Document::new();
    doc.add(StringField::from_string("id", id.to_string(), Store::No)?);
    doc.add(NumericDocValuesField::new("id", id as i64));
    if let Some(point) = point {
      doc.add(Geo3DPoint::from_xyz_with_planet_model(
        "point",
        planet_model.clone(),
        point.x,
        point.y,
        point.z,
      )?);
    }
    w.add_document(doc)?;
    if id > 0 && random.random_range(0..100) == 42 {
      let id_to_delete = random.random_range(0..id);
      w.delete_documents_with_terms(vec![Term::from_text("id", id_to_delete.to_string())])?;
      deleted.insert(id_to_delete);
      if cfg!(feature = "test_log_verbose") {
        eprintln!("  delete id={id_to_delete}");
      }
    }
  }
  if random.random::<bool>() {
    w.force_merge(1)?;
  }
  let r = Arc::new(directory_reader::open_from_writer(&w)?);
  if cfg!(feature = "test_log_verbose") {
    println!("TEST: using reader {r}");
  }
  w.close()?;
  // Leave the reader unwrapped so the Geo3D query can see the point data.
  let s = new_searcher_with_wrap(random, r.clone(), false)?;
  let iters = at_least(random, 100);
  for _ in 0..iters {
    let query = random_3d_query(random, "point", planet_model)?;
    if cfg!(feature = "test_log_verbose") {
      eprintln!("  using query: {}", query.to_string("")?);
    }
    let hits = s.search_with_collector_manager(
      query.clone(),
      &FixedBitSetCollector::create_manager(r.max_doc()?),
    )?;
    if cfg!(feature = "test_log_verbose") {
      eprintln!("  hitCount: {}", hits.cardinality());
    }
    let mut doc_id_to_id =
      MultiDocValues::get_numeric_values(r.clone(), "id")?.expect("numeric ids");
    for doc_id in 0..r.max_doc()? {
      assert_eq!(doc_id, doc_id_to_id.next_doc()?);
      let id = doc_id_to_id.long_value()? as usize;
      let point = points[id].as_ref();
      let unquantized_point = unquantized_points[id].as_ref();
      if let (Some(point), Some(unquantized_point)) = (point, unquantized_point) {
        let shape = query.get_shape();
        let mut bounds = XYZBounds::new();
        shape.get_bounds(&mut bounds)?;
        let solid = XYZSolidFactory::make_xyz_solid(
          planet_model.clone(),
          bounds.get_minimum_x().expect("minimum X"),
          bounds.get_maximum_x().expect("maximum X"),
          bounds.get_minimum_y().expect("minimum Y"),
          bounds.get_maximum_y().expect("maximum Y"),
          bounds.get_minimum_z().expect("minimum Z"),
          bounds.get_maximum_z().expect("maximum Z"),
        )?;
        let expected = !deleted.contains(&id) && shape.is_within_vector(point)?;
        if hits.get(doc_id as usize)? != expected {
          let mut b = if expected {
            format!("FAIL: id={id} should have matched but did not\n")
          } else {
            format!("FAIL: id={id} should not have matched but did\n")
          };
          b.push_str(&format!("  shape={shape}\n  bounds={bounds}\n"));
          b.push_str(&format!(
            "  world bounds=( minX={} maxX={} minY={} maxY={} minZ={} maxZ={}\n",
            format_java_float(planet_model.get_minimum_x_value()),
            format_java_float(planet_model.get_maximum_x_value()),
            format_java_float(planet_model.get_minimum_y_value()),
            format_java_float(planet_model.get_maximum_y_value()),
            format_java_float(planet_model.get_minimum_z_value()),
            format_java_float(planet_model.get_maximum_z_value())
          ));
          b.push_str(&format!(
            "  quantized point={point} within shape? {} within bounds? {}\n",
            shape.is_within_vector(point)?,
            solid.is_within_vector(point)?
          ));
          b.push_str(&format!(
            "  unquantized point={unquantized_point} within shape? {} within bounds? {}\n",
            shape.is_within_vector(unquantized_point)?,
            solid.is_within_vector(unquantized_point)?
          ));
          b.push_str(&format!(
            "  docID={doc_id} deleted?={}\n  query={}\n",
            deleted.contains(&id),
            query.to_string("")?
          ));
          b.push_str(&format!(
            "  explanation:\n    {}",
            explain(
              "point",
              shape,
              point,
              unquantized_point,
              s.get_top_reader_context(),
              doc_id
            )?
            .replace('\n', "\n  ")
          ));
          panic!("{b}");
        }
      } else {
        assert!(!hits.get(doc_id as usize)?);
      }
    }
  }
  IOUtils::use_or_suppress_result(r.close(), dir.close())
}

/// Check the field and first coordinate label without depending on floating-point formatting.
#[test]
fn test_to_string() -> Result<()> {
  let point = Geo3DPoint::new_with_planet_model(
    "point",
    random_planet_model(&mut random()),
    44.244272,
    7.769736,
  )?;
  let string_to_compare = "Geo3DPoint <point: x=";
  assert_eq!(
    string_to_compare,
    &point.to_string()[..string_to_compare.len()]
  );
  Ok(())
}

/// Check the field, shape, planet and start of the latitude, allowing for rounding in later digits.
#[test]
fn test_shape_query_to_string() -> Result<()> {
  let string_to_compare = "PointInGeo3DShapeQuery: field=point: Shape: GeoStandardCircle: {planetmodel=PlanetModel.WGS84, center=[lat=0.7";
  assert_eq!(
    string_to_compare,
    &Geo3DPoint::new_shape_query(
      "point",
      GeoCircleFactory::make_geo_circle(
        Arc::clone(&WGS84),
        to_radians(44.244272),
        to_radians(7.769736),
        0.1
      )?
    )?
    .to_string("")?[..string_to_compare.len()]
  );
  Ok(())
}

fn get_directory<R: Rng + ?Sized>(random: &mut R) -> Result<Arc<DirEnum>> {
  new_directory_shared(random)
}

/// Both the field and the shape contribute to query equality.
#[test]
fn test_equals() -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random);
  let shape = random_shape(&mut random, &planet_model)?;
  let q = Geo3DPoint::new_shape_query("point", shape.clone())?;
  assert_eq!(q, Geo3DPoint::new_shape_query("point", shape.clone())?);
  assert_ne!(q, Geo3DPoint::new_shape_query("point2", shape.clone())?);
  // Generate a different random shape.
  let shape2 = loop {
    let shape2 = random_shape(&mut random, &planet_model)?;
    if shape != shape2 {
      break shape2;
    }
  };
  assert_ne!(q, Geo3DPoint::new_shape_query("point", shape2)?);
  Ok(())
}

/// Generate polygons on both sides of the 180-degree threshold.
#[test]
fn test_complex_polygons() -> Result<()> {
  let mut random = random();
  let pm = random_planet_model(&mut random);
  // Pick a random pole.
  let random_pole = GeoPoint::new(
    &pm,
    to_radians(GeoTestUtil::next_latitude(&mut random)),
    to_radians(GeoTestUtil::next_longitude(&mut random)),
  )?;
  let iters = at_least(&mut random, 100);
  for _ in 0..iters {
    // Create a polygon smaller than 180 degrees.
    make_poly(&mut random, &pm, &random_pole, true, true)?;
  }
  let iters = at_least(&mut random, 100);
  for _ in 0..iters {
    // Create a polygon larger than 180 degrees.
    make_poly(&mut random, &pm, &random_pole, false, true)?;
  }
  Ok(())
}

const MINIMUM_EDGE_ANGLE: f64 = to_radians(5.0);
const MINIMUM_ARC_ANGLE: f64 = to_radians(1.0);

/// Generate a polygon around a pole with the requested winding. Picking vertices
/// independently makes it hard to control the winding of an outer ring and its holes.
fn make_poly<R: Rng + ?Sized>(
  random: &mut R,
  pm: &PlanetModel,
  pole: &GeoPoint,
  clockwise_desired: bool,
  _create_holes: bool,
) -> Result<Polygon> {
  // Arrange the outer ring around the supplied pole. Each hole would need
  // a pole of its own inside the parent polygon.
  let point_count = TestUtil::next_int(random, 3, 10) as usize;
  // Spread the vertices around the pole. Choose each angle from the remaining
  // arc, allowing at most 180 degrees and leaving room for subsequent edges.
  let mut angles = vec![0.0; point_count];
  let mut arc_distance = vec![0.0; point_count];
  let mut accumulated_angle = 0.0;
  for i in 0..point_count {
    let remaining_edge_count = point_count - i;
    let remaining_angle = 2.0 * PI - accumulated_angle;
    if remaining_edge_count == 1 {
      angles[i] = remaining_angle;
    } else {
      // Limit the angle to 180 degrees and leave at least the minimum for every later edge.
      let mut maximum_angle =
        remaining_angle - (remaining_edge_count - 1) as f64 * MINIMUM_EDGE_ANGLE;
      if maximum_angle > PI {
        maximum_angle = PI;
      }
      // With at least three vertices, start with the minimum edge angle.
      let minimum_angle = MINIMUM_EDGE_ANGLE;
      let angle = random.random::<f64>() * (maximum_angle - minimum_angle) + minimum_angle;
      angles[i] = angle;
      accumulated_angle += angle;
    }
    // Leave a margin at the lower end of the range.
    arc_distance[i] = random.random::<f64>() * (PI * 0.5 - MINIMUM_ARC_ANGLE) + MINIMUM_ARC_ANGLE;
  }
  if clockwise_desired {
    // Reverse the signs.
    for angle in &mut angles {
      *angle = -*angle;
    }
  }
  // Convert the angles and arc distances to points in the requested order.
  let poly_points = convert_to_points(pm, pole, &angles, &arc_distance);
  // Hole generation is disabled until the selection of interior poles is reliable.
  // The plan is to try up to two holes, reverse their winding, and reject any
  // ring whose vertices lie outside the parent or whose edges cross its boundary.
  let holes = Vec::new();
  // Close the ring by repeating the first point.
  let mut lats = vec![0.0; poly_points.len() + 1];
  let mut lons = vec![0.0; poly_points.len() + 1];
  for (i, point) in poly_points.iter().enumerate() {
    lats[i] = point.get_latitude() * 180.0 / PI;
    lons[i] = point.get_longitude() * 180.0 / PI;
  }
  lats[poly_points.len()] = lats[0];
  lons[poly_points.len()] = lons[0];
  Polygon::new(lats, lons, holes)
}

/// Compute the pole's sines and cosines once for all point rotations.
fn convert_to_points(
  pm: &PlanetModel,
  pole: &GeoPoint,
  angles: &[f64],
  arc_distances: &[f64],
) -> Vec<GeoPoint> {
  let (sin_latitude, cos_latitude) = java_sin_cos(pole.get_latitude());
  let (sin_longitude, cos_longitude) = java_sin_cos(pole.get_longitude());
  let mut rval = Vec::with_capacity(angles.len());
  for i in 0..angles.len() {
    rval.push(create_point(
      pm,
      angles[i],
      arc_distances[i],
      sin_latitude,
      cos_latitude,
      sin_longitude,
      cos_longitude,
    ));
  }
  rval
}

/// Place a point at the requested angle and arc distance around the pole.
fn create_point(
  pm: &PlanetModel,
  angle: f64,
  arc_distance: f64,
  sin_latitude: f64,
  cos_latitude: f64,
  sin_longitude: f64,
  cos_longitude: f64,
) -> GeoPoint {
  // Start in unit space looking along the X axis. The angle is in the Y-Z plane
  // and the arc distance determines X.
  let (yz_scale, x) = java_sin_cos(arc_distance);
  let (sin_angle, cos_angle) = java_sin_cos(angle);
  let y = cos_angle * yz_scale;
  let z = sin_angle * yz_scale;
  // Rotate (1, 0, 0) onto the pole. A rotation by t maps (x, y) to
  // (x cos t - y sin t, x sin t + y cos t).
  // GeoPolygonFactory moves the pole to the X axis in two steps.
  //   x1 =  x cos lon + y sin lon, y1 = -x sin lon + y cos lon, z1 = z
  //   x2 = x1 cos lat + z1 sin lat, y2 = y1, z2 = -x1 sin lat + z1 cos lat
  // Undo those rotations in reverse order. Negating the angle changes the
  // sign of its sine and leaves its cosine unchanged.
  let x1 = x * cos_latitude - z * sin_latitude;
  let y1 = y;
  let z1 = x * sin_latitude + z * cos_latitude;
  let x2 = x1 * cos_longitude - y1 * sin_longitude;
  let y2 = x1 * sin_longitude + y1 * cos_longitude;
  let z2 = z1;
  // Scale the result onto the surface of the planet.
  pm.create_surface_point_xyz(x2, y2, z2)
}

/// Check that all vertices are inside and no edge intersects the outer ring.
/// The hole generator that uses this check is disabled.
#[allow(dead_code)]
fn verify_polygon<S: GeoPolygon>(
  pm: &PlanetModel,
  polygon: &Polygon,
  outside_polygon: &S,
) -> Result<bool> {
  let lats = polygon.get_poly_lats();
  let lons = polygon.get_poly_lons();
  let mut poly_points = Vec::with_capacity(lats.len() - 1);
  for i in 0..lats.len() - 1 {
    let new_point = GeoPoint::new(pm, to_radians(lats[i]), to_radians(lons[i]))?;
    if !outside_polygon.is_within_vector(&new_point)? {
      return Ok(false);
    }
    poly_points.push(new_point);
  }
  // Only the bordering planes are needed to test each edge for intersections.
  for plane_index in 0..poly_points.len() {
    let start_point = &poly_points[plane_index];
    let end_point = &poly_points[legal_index(plane_index as isize + 1, poly_points.len())];
    let before_start_point = &poly_points[legal_index(plane_index as isize - 1, poly_points.len())];
    let after_end_point = &poly_points[legal_index(plane_index as isize + 2, poly_points.len())];
    let before_plane = SidedPlane::new(end_point, before_start_point, start_point)?;
    let after_plane = SidedPlane::new(start_point, end_point, after_end_point)?;
    let plane = Plane::from_points(start_point, end_point)?;
    // Reject any edge that crosses the outer polygon.
    if outside_polygon.intersects(&plane, &[] as &[GeoPoint], &[&before_plane, &after_plane])? {
      return Ok(false);
    }
  }
  Ok(true)
}

/// Wrap one adjacent index around the closed ring.
#[allow(dead_code)]
fn legal_index(mut index: isize, size: usize) -> usize {
  if index >= size as isize {
    index -= size as isize;
  }
  if index < 0 {
    index += size as isize;
  }
  index as usize
}

/// Each decoded coordinate is within one encoding step of the original.
#[test]
fn test_encode_decode_ceil() -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random);
  // Allow one decoding step for quantization error.
  let encoding_tolerance = planet_model.decode;
  let iters = at_least(&mut random, 10000);
  for _ in 0..iters {
    let point = GeoPoint::new(
      &planet_model,
      to_radians(GeoTestUtil::next_latitude(&mut random)),
      to_radians(GeoTestUtil::next_longitude(&mut random)),
    )?;
    let x_enc = planet_model.decode_value(planet_model.encode_value(point.x)?);
    assert!(
      f64_equals(point.x, x_enc, encoding_tolerance),
      "x={} xEnc={} diff={}",
      format_java_float(point.x),
      format_java_float(x_enc),
      format_java_float(point.x - x_enc)
    );
    let y_enc = planet_model.decode_value(planet_model.encode_value(point.y)?);
    assert!(
      f64_equals(point.y, y_enc, encoding_tolerance),
      "y={} yEnc={} diff={}",
      format_java_float(point.y),
      format_java_float(y_enc),
      format_java_float(point.y - y_enc)
    );
    let z_enc = planet_model.decode_value(planet_model.encode_value(point.z)?);
    assert!(
      f64_equals(point.z, z_enc, encoding_tolerance),
      "z={} zEnc={} diff={}",
      format_java_float(point.z),
      format_java_float(z_enc),
      format_java_float(point.z - z_enc)
    );
  }
  // Check zero and both extremes explicitly.
  let planet_max = planet_model.get_maximum_magnitude();
  for value in [0.0, -planet_max, planet_max] {
    assert!(f64_equals(
      value,
      planet_model.decode_value(planet_model.encode_value(value)?),
      encoding_tolerance
    ));
  }
  Ok(())
}

/// Decoding the floor must always round down, including at cell boundaries.
#[test]
fn test_encode_decode_rounds_down() -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random);
  let iters = at_least(&mut random, 1000);
  for _ in 0..iters {
    let lat_base = GeoTestUtil::next_latitude(&mut random);
    let lon_base = GeoTestUtil::next_longitude(&mut random);
    // Step through representable coordinates above the starting point.
    let mut lat = lat_base;
    let mut lon = lon_base;
    for _ in 0..1000 {
      lat = (90.0_f64).min(lat.next_up());
      lon = (180.0_f64).min(lon.next_up());
      let point = GeoPoint::new(&planet_model, to_radians(lat), to_radians(lon))?;
      let point_enc = GeoPoint::from_xyz(
        Geo3DUtil::decode_value_floor(planet_model.encode_value(point.x)?, &planet_model),
        Geo3DUtil::decode_value_floor(planet_model.encode_value(point.y)?, &planet_model),
        Geo3DUtil::decode_value_floor(planet_model.encode_value(point.z)?, &planet_model),
      );
      assert!(point_enc.x <= point.x);
      assert!(point_enc.y <= point.y);
      assert!(point_enc.z <= point.z);
    }
    // Start again and step below the original coordinates.
    lat = lat_base;
    lon = lon_base;
    for _ in 0..1000 {
      lat = (-90.0_f64).max(lat.next_down());
      lon = (-180.0_f64).max(lon.next_down());
      let point = GeoPoint::new(&planet_model, to_radians(lat), to_radians(lon))?;
      let point_enc = GeoPoint::from_xyz(
        Geo3DUtil::decode_value_floor(planet_model.encode_value(point.x)?, &planet_model),
        Geo3DUtil::decode_value_floor(planet_model.encode_value(point.y)?, &planet_model),
        Geo3DUtil::decode_value_floor(planet_model.encode_value(point.z)?, &planet_model),
      );
      assert!(point_enc.x <= point.x);
      assert!(point_enc.y <= point.y);
      assert!(point_enc.z <= point.z);
    }
  }
  Ok(())
}

/// The first cell starts at the minimum coordinate of the planet.
#[test]
fn test_min_value_quantization() -> Result<()> {
  let planet_model = random_planet_model(&mut random());
  let encoded = planet_model.min_encoded_value;
  let min_value = -planet_model.get_maximum_magnitude();
  // Normal decoding.
  let decoded = planet_model.decode_value(encoded);
  assert!(f64_equals(min_value, decoded, 0.0));
  assert_eq!(encoded, planet_model.encode_value(decoded)?);
  // The floor is the minimum itself.
  let decoded_floor = Geo3DUtil::decode_value_floor(encoded, &planet_model);
  assert!(f64_equals(min_value, decoded_floor, 0.0));
  assert_eq!(encoded, planet_model.encode_value(decoded_floor)?);
  // The ceiling is higher but still encodes to the same integer.
  let decoded_ceiling = Geo3DUtil::decode_value_ceil(encoded, &planet_model);
  assert!(decoded_ceiling > min_value);
  assert_eq!(encoded, planet_model.encode_value(decoded_ceiling)?);
  Ok(())
}

/// The last cell ends at the maximum coordinate of the planet.
#[test]
fn test_max_value_quantization() -> Result<()> {
  let planet_model = random_planet_model(&mut random());
  let encoded = planet_model.max_encoded_value;
  let max_value = planet_model.get_maximum_magnitude();
  // Normal decoding.
  let decoded = planet_model.decode_value(encoded);
  assert!(f64_equals(max_value, decoded, 0.0));
  assert_eq!(encoded, planet_model.encode_value(decoded)?);
  // The floor is lower but still encodes to the same integer.
  let decoded_floor = Geo3DUtil::decode_value_floor(encoded, &planet_model);
  assert!(decoded_floor < max_value);
  assert_eq!(encoded, planet_model.encode_value(decoded_floor)?);
  // The ceiling is the maximum itself.
  let decoded_ceiling = Geo3DUtil::decode_value_ceil(encoded, &planet_model);
  assert!(f64_equals(max_value, decoded_ceiling, 0.0));
  assert_eq!(encoded, planet_model.encode_value(decoded_ceiling)?);
  Ok(())
}

/// As in TestGeoEncodingUtils.testLatitudeQuantization, check the decoded value
/// of each sampled integer, the edges of its interval and random doubles inside it.
/// Each successive integer advances the floor by one decoding step.
#[test]
fn test_quantization() -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random);
  for _ in 0..10000 {
    let encoded = random.random::<i32>();
    if encoded <= planet_model.min_encoded_value {
      continue;
    }
    if encoded >= planet_model.max_encoded_value {
      continue;
    }
    let min = f64::from(encoded) * planet_model.decode;
    let decoded = Geo3DUtil::decode_value_floor(encoded, &planet_model);
    // The floor must be exact and round-trip to the original integer.
    assert!(f64_equals(min, decoded, 0.0));
    assert_eq!(encoded, planet_model.encode_value(decoded)?);
    if encoded != i32::MAX {
      // The next integer starts the next cell. Every double in [min, max)
      // must encode to the current integer.
      let max = min + planet_model.decode;
      assert!(f64_equals(
        max,
        Geo3DUtil::decode_value_floor(encoded + 1, &planet_model),
        0.0
      ));
      assert_eq!(encoded + 1, planet_model.encode_value(max)?);
      // Check the first and last doubles strictly between the endpoints.
      let min_edge = min.next_up();
      let max_edge = max.next_down();
      assert_eq!(encoded, planet_model.encode_value(min_edge)?);
      assert_eq!(encoded, planet_model.encode_value(max_edge)?);
      // Sample the interval in sortable bit order.
      let min_bits = NumericUtils::double_to_sortable_long(min_edge);
      let max_bits = NumericUtils::double_to_sortable_long(max_edge);
      for _ in 0..100 {
        let value = NumericUtils::sortable_long_to_double(TestUtil::next_long(
          &mut random,
          min_bits,
          max_bits,
        ));
        // Round down to the same cell.
        assert_eq!(encoded, planet_model.encode_value(value)?);
      }
    }
  }
  Ok(())
}

/// A second encode/decode cycle must preserve the first decoded coordinates.
#[test]
fn test_encode_decode_is_stable() -> Result<()> {
  let mut random = random();
  let planet_model = random_planet_model(&mut random);
  let iters = at_least(&mut random, 1000);
  for _ in 0..iters {
    let lat = GeoTestUtil::next_latitude(&mut random);
    let lon = GeoTestUtil::next_longitude(&mut random);
    let point = GeoPoint::new(&planet_model, to_radians(lat), to_radians(lon))?;
    // Encode and decode each coordinate.
    let point_enc = GeoPoint::from_xyz(
      planet_model.decode_value(planet_model.encode_value(point.x)?),
      planet_model.decode_value(planet_model.encode_value(point.y)?),
      planet_model.decode_value(planet_model.encode_value(point.z)?),
    );
    // Repeat the same operation on the decoded point.
    let point_enc2 = GeoPoint::from_xyz(
      planet_model.decode_value(planet_model.encode_value(point_enc.x)?),
      planet_model.decode_value(planet_model.encode_value(point_enc.y)?),
      planet_model.decode_value(planet_model.encode_value(point_enc.z)?),
    );
    assert!(f64_equals(point_enc.x, point_enc2.x, 0.0));
    assert!(f64_equals(point_enc.y, point_enc2.y, 0.0));
    assert!(f64_equals(point_enc.z, point_enc2.z, 0.0));
  }
  Ok(())
}

/// Only the point near the equator lies within 0.01 radians of the origin.
#[test]
fn test_distance_query() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
  let planet_model = random_planet_model(&mut random);
  // Index two points.
  let mut doc = Document::new();
  doc.add(Geo3DPoint::new_with_planet_model(
    "field",
    planet_model.clone(),
    0.1,
    0.1,
  )?);
  w.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(Geo3DPoint::new_with_planet_model(
    "field",
    planet_model.clone(),
    90.0,
    1.0,
  )?);
  w.add_document(&mut random, doc)?;
  // Search the index after closing the writer.
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;
  // On every planet model, one point should be inside and the other outside.
  let q = Geo3DPoint::new_distance_query(
    "field",
    planet_model.clone(),
    0.0,
    0.0,
    planet_model.get_mean_radius() * 0.01,
  )?;
  assert_eq!(1, searcher.count(q)?);
  let closed = IOUtils::use_or_suppress_result(w.close(&mut random), reader.close());
  IOUtils::use_or_suppress_result(closed, dir.close())
}

/// Bounds may extend slightly beyond the extrema. Clamp before encoding.
fn encode_value_lenient(mut x: f64, planet_model: &PlanetModel) -> Result<i32> {
  let planet_max = planet_model.get_maximum_magnitude();
  if x > planet_max {
    x = planet_max;
  } else if x < -planet_max {
    x = -planet_max;
  }
  planet_model.encode_value(x)
}

/// Record the full path to the target in a first traversal, then trace the
/// decisions made by the query's real visitor on that path.
struct ExplainingVisitor<'a, S: GeoShape, V: IntersectVisitor> {
  shape: &'a S,
  target_doc_point: &'a GeoPoint,
  scaled_doc_point: &'a GeoPoint,
  inner: V,
  // The BKD compare callback borrows its visitor immutably. Only the diagnostic
  // stack, cursor and output need to be updated during this callback.
  stack: State<Vec<ExplainingCell>>,
  stack_to_target_doc: Option<Vec<ExplainingCell>>,
  target_doc_id: i32,
  num_dims: usize,
  bytes_per_dim: usize,
  target_stack_upto: State<usize>,
  b: State<String>,
  // Return CROSSES for every cell on the first pass. This forces a full BKD
  // scan so we can locate the leaf block containing the target document.
  first_phase: bool,
}

impl<'a, S: GeoShape, V: IntersectVisitor> ExplainingVisitor<'a, S, V> {
  #[allow(clippy::too_many_arguments)]
  fn new(
    shape: &'a S,
    target_doc_point: &'a GeoPoint,
    scaled_doc_point: &'a GeoPoint,
    inner: V,
    target_doc_id: i32,
    num_dims: usize,
    bytes_per_dim: usize,
    b: String,
  ) -> Self {
    Self {
      shape,
      target_doc_point,
      scaled_doc_point,
      inner,
      target_doc_id,
      num_dims,
      bytes_per_dim,
      b: State::new(b),
      stack: State::new(Vec::new()),
      stack_to_target_doc: None,
      target_stack_upto: State::new(0),
      first_phase: true,
    }
  }

  fn start_second_phase(&mut self) -> Result<()> {
    if !self.first_phase {
      return Err(LuceneError::illegal_state("already started second phase"));
    }
    if self.stack_to_target_doc.is_none() {
      self.b.get_mut().push_str(&format!(
        "target docID={} was never seen in points!\n",
        self.target_doc_id
      ));
    }
    self.first_phase = false;
    self.stack.get_mut().clear();
    Ok(())
  }
}

impl<S: GeoShape, V: IntersectVisitor> IntersectVisitor for ExplainingVisitor<'_, S, V> {
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    assert!(!self.first_phase);
    if doc_id == self.target_doc_id {
      self
        .b
        .get_mut()
        .push_str(&format!("leaf visit docID={doc_id}\n"));
    }
    Ok(())
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    if self.first_phase {
      if doc_id == self.target_doc_id {
        assert!(self.stack_to_target_doc.is_none());
        self.stack_to_target_doc = Some(self.stack.get_mut().clone());
        self
          .b
          .get_mut()
          .push_str("  full BKD path to target doc:\n");
        for cell in self.stack.get_mut() {
          self.b.get_mut().push_str(&format!(
            "    {}\n",
            cell.describe(self.shape, self.target_doc_point, self.scaled_doc_point)?
          ));
        }
      }
    } else if doc_id == self.target_doc_id {
      let x = Geo3DPoint::decode_dimension(packed_value, 0, self.shape.get_planet_model());
      let y = Geo3DPoint::decode_dimension(
        packed_value,
        BitUtil::INT_BYTES,
        self.shape.get_planet_model(),
      );
      let z = Geo3DPoint::decode_dimension(
        packed_value,
        2 * BitUtil::INT_BYTES,
        self.shape.get_planet_model(),
      );
      self.b.get_mut().push_str(&format!(
        "leaf visit docID={doc_id} x={} y={} z={}\n",
        format_java_float(x),
        format_java_float(y),
        format_java_float(z)
      ));
      self.inner.visit_with_packed_value(doc_id, packed_value)?;
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    let cell = ExplainingCell::new(min_packed_value, max_packed_value);
    // TODO: Reconstructing the BKD recursion from cell bounds is awkward, but
    // it keeps this diagnostic out of both the visitor API and BKDReader.
    if self.first_phase {
      // Pop until the top of the stack contains the current cell.
      let mut stack = self.stack.take();
      while stack
        .last()
        .is_some_and(|p| !p.contains(&cell, self.num_dims, self.bytes_per_dim))
      {
        stack.pop();
      }
      // Push the new cell onto the path.
      stack.push(cell);
      self.stack.set(stack);
      Ok(Relation::CellCrossesQuery)
    } else {
      let result = self.inner.compare(min_packed_value, max_packed_value)?;
      let stack = self
        .stack_to_target_doc
        .as_ref()
        .ok_or_else(|| LuceneError::illegal_state("target was not seen in points"))?;
      let upto = self.target_stack_upto.get();
      if upto < stack.len() && cell == stack[upto] {
        let mut b = self.b.take();
        let relation = match result {
          Relation::CellInsideQuery => "CELL_INSIDE_QUERY",
          Relation::CellOutsideQuery => "CELL_OUTSIDE_QUERY",
          Relation::CellCrossesQuery => "CELL_CROSSES_QUERY",
        };
        b.push_str(&format!(
          "  on cell {}, wrapped visitor returned {relation}\n",
          stack[upto].describe(self.shape, self.target_doc_point, self.scaled_doc_point)?
        ));
        self.b.set(b);
        self.target_stack_upto.set(upto + 1);
      }
      Ok(result)
    }
  }
}

/// Snapshot the packed limits before the point tree reuses its byte buffers.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ExplainingCell {
  min_packed_value: Vec<u8>,
  max_packed_value: Vec<u8>,
}

impl ExplainingCell {
  fn new(min_packed_value: &[u8], max_packed_value: &[u8]) -> Self {
    Self {
      min_packed_value: min_packed_value.to_vec(),
      max_packed_value: max_packed_value.to_vec(),
    }
  }

  /// Returns whether the other cell lies entirely within this one.
  fn contains(&self, other: &Self, num_dims: usize, bytes_per_dim: usize) -> bool {
    for dim in 0..num_dims {
      let offset = bytes_per_dim * dim;
      let range = offset..offset + bytes_per_dim;
      // Does the other cell extend below this minimum?
      if other.min_packed_value[range.clone()] < self.min_packed_value[range.clone()] {
        return false;
      }
      // Does the other cell extend above this maximum?
      if other.max_packed_value[range.clone()] > self.max_packed_value[range] {
        return false;
      }
    }
    true
  }

  /// Decode the complete cell and compare it to both versions of the target point.
  fn describe<S: GeoShape>(
    &self,
    shape: &S,
    target_doc_point: &GeoPoint,
    scaled_doc_point: &GeoPoint,
  ) -> Result<String> {
    let model = shape.get_planet_model();
    let x_min = Geo3DUtil::decode_value_floor(
      NumericUtils::sortable_bytes_to_int(&self.min_packed_value, 0),
      model,
    );
    let x_max = Geo3DUtil::decode_value_ceil(
      NumericUtils::sortable_bytes_to_int(&self.max_packed_value, 0),
      model,
    );
    let y_min = Geo3DUtil::decode_value_floor(
      NumericUtils::sortable_bytes_to_int(&self.min_packed_value, BitUtil::INT_BYTES),
      model,
    );
    let y_max = Geo3DUtil::decode_value_ceil(
      NumericUtils::sortable_bytes_to_int(&self.max_packed_value, BitUtil::INT_BYTES),
      model,
    );
    let z_min = Geo3DUtil::decode_value_floor(
      NumericUtils::sortable_bytes_to_int(&self.min_packed_value, 2 * BitUtil::INT_BYTES),
      model,
    );
    let z_max = Geo3DUtil::decode_value_ceil(
      NumericUtils::sortable_bytes_to_int(&self.max_packed_value, 2 * BitUtil::INT_BYTES),
      model,
    );
    let xyz_solid =
      XYZSolidFactory::make_xyz_solid(model.clone(), x_min, x_max, y_min, y_max, z_min, z_max)?;
    let relationship = xyz_solid.get_relationship(shape)?;
    let point_within_cell = xyz_solid.is_within_vector(target_doc_point)?;
    let scaled_within_cell = xyz_solid.is_within_vector(scaled_doc_point)?;
    let relationship_string = match relationship {
      CONTAINS => "CONTAINS",
      WITHIN => "WITHIN",
      OVERLAPS => "OVERLAPS",
      DISJOINT => "DISJOINT",
      _ => "UNKNOWN",
    };
    Ok(format!(
      "Cell(x={} TO {} y={} TO {} z={} TO {}); Shape relationship = {relationship_string}; Quantized point within cell = {point_within_cell}; Unquantized point within cell = {scaled_within_cell}",
      format_java_float(x_min),
      format_java_float(x_max),
      format_java_float(y_min),
      format_java_float(y_max),
      format_java_float(z_min),
      format_java_float(z_max)
    ))
  }
}

/// Explain a mismatch by walking the target leaf twice with the same visitor.
fn explain<S: GeoShape, IRC: IndexReaderContext>(
  field_name: &str,
  shape: &S,
  target_doc_point: &GeoPoint,
  scaled_doc_point: &GeoPoint,
  reader: &IRC,
  doc_id: i32,
) -> Result<String> {
  let mut bounds = XYZBounds::new();
  shape.get_bounds(&mut bounds)?;
  // Find the leaf reader that owns the target document.
  let sub_index = ReaderUtil::sub_index_with_leaves(doc_id, reader.leaves()?);
  let leaf_reader = reader.leaves()?[sub_index].reader();
  let b = format!(
    "target is in leaf {leaf_reader} of full reader {}\n",
    reader.reader()
  );
  let mut hits = DocIdSetBuilder::new(leaf_reader.max_doc()?);
  let mut visitor = ExplainingVisitor::new(
    shape,
    target_doc_point,
    scaled_doc_point,
    PointInShapeIntersectVisitor::new(&mut hits, shape, &bounds)?,
    doc_id - reader.leaves()?[sub_index].doc_base as i32,
    3,
    BitUtil::INT_BYTES,
    b,
  );
  // First pass: find the BKD path to the target document.
  leaf_reader
    .get_point_values(field_name)?
    .expect("point values")
    .intersect(&mut visitor)?;
  // Second pass: record the wrapped visitor's decisions along that path.
  visitor.start_second_phase()?;
  leaf_reader
    .get_point_values(field_name)?
    .expect("point values")
    .intersect(&mut visitor)?;
  Ok(visitor.b.into_inner())
}
