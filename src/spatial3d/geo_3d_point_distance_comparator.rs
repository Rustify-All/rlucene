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
use crate::core::index::doc_values::DocValues;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::search::dummy::dummy_disi::DummyDISI;
use crate::core::search::field_comparator::FieldComparator;
use crate::core::search::leaf_field_comparator::{LeafFieldComparator, LeafFieldComparatorEnum};
use crate::core::search::scorable::Scorable;
use crate::core::util::ToInt;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geo_3d_doc_values_field::Geo3DDocValuesField;
use crate::spatial3d::geom::distance_style::ARC;
use crate::spatial3d::geom::geo_distance_shape::GeoDistanceShape;
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::standard_objects::GeoDistanceSortShape;
use crate::spatial3d::geom::xyz_bounds::XYZBounds;
use std::sync::Arc;

/// Compares documents by distance from an origin point using a `GeoDistanceShape`.
///
/// When the least competitive item on the priority queue changes (`set_bottom`), we recompute a
/// bounding box representing competitive distance to the top-N. Then in `compare_bottom`, we can
/// quickly reject hits based on bounding box alone without computing distance for every element.
pub struct Geo3DPointDistanceComparator {
  field: String,
  distance_shape: GeoDistanceSortShape,
  planet_model: Arc<PlanetModel>,
  values: Vec<f64>,
  bottom_distance: f64,
  top_value: f64,
  priority_queue_bounds: Option<XYZBounds>,

  // The number of times set_bottom has been called (adversary protection).
  set_bottom_counter: i32,
}

impl Geo3DPointDistanceComparator {
  /// Allocates one distance slot per requested hit.
  pub(crate) fn new(
    field: String,
    planet_model: Arc<PlanetModel>,
    distance_shape: GeoDistanceSortShape,
    num_hits: usize,
  ) -> Self {
    Self {
      field,
      distance_shape,
      planet_model,
      values: vec![0.0; num_hits],
      bottom_distance: 0.0,
      top_value: 0.0,
      priority_queue_bounds: None,
      set_bottom_counter: 0,
    }
  }
}

impl FieldComparator for Geo3DPointDistanceComparator {
  type V = f64;

  fn compare(&self, slot1: usize, slot2: usize) -> i32 {
    CoreHelper::compare_f64(self.values[slot1], self.values[slot2]).to_int()
  }

  fn set_top_value(&mut self, value: Self::V) -> Result<()> {
    self.top_value = value;
    Ok(())
  }

  type LeafFieldComparator<LR>
    = LeafFieldComparatorEnum<LR>
  where
    LR: LeafReader;

  fn get_leaf_comparator<LR>(
    &mut self,
    context: &LeafReaderContext<LR>,
  ) -> Result<Self::LeafFieldComparator<LR>>
  where
    LR: LeafReader,
  {
    let reader = context.reader();
    if let Some(info) = reader.get_field_infos()?.field_info_by_name(&self.field)? {
      Geo3DDocValuesField::check_compatible(info.as_ref())?;
    }
    let current_docs = DocValues::get_sorted_numeric(reader, &self.field)?;
    Ok(LeafFieldComparatorEnum::geo_3d_distance(
      &self.distance_shape,
      current_docs,
    ))
  }

  fn value(&self, slot: usize) -> Option<Self::V> {
    // Convert the stored arc distance to meters when publishing a hit.
    Some(self.values[slot] * self.planet_model.get_mean_radius())
  }

  fn compare_values(&self, first: Option<&Self::V>, second: Option<&Self::V>) -> Result<i32> {
    Ok(match (first, second) {
      (None, None) => 0,
      (None, Some(_)) => -1,
      (Some(_), None) => 1,
      (Some(first), Some(second)) => CoreHelper::compare_f64(*first, *second).to_int(),
    })
  }
}

/// Owns the current segment's sorted numeric iterator while the parent comparator
/// retains the distance slots and the threshold across segments.
pub struct Geo3DPointDistanceLeafComparator<DVS, Shape> {
  pub(crate) current_docs: DVS,
  // Selected together with the cursor when opening the leaf.
  pub(crate) distance_shape: Arc<Shape>,
}

impl<DVS: SortedNumericDocValues, Shape: GeoDistanceShape> LeafFieldComparator
  for Geo3DPointDistanceLeafComparator<DVS, Shape>
{
  type FieldComparator = Geo3DPointDistanceComparator;
  fn set_scorer<S>(
    &mut self,
    _scorer: &mut S,
    _comparator: &mut Self::FieldComparator,
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    Ok(())
  }

  fn set_bottom(&mut self, slot: usize, comparator: &mut Self::FieldComparator) -> Result<()> {
    comparator.bottom_distance = comparator.values[slot];
    // Make bounding boxes to exclude non-competitive hits, but start
    // sampling if called too much. Avoid making gobs of bounding boxes
    // in the worst case (e.g. backwards distance order).
    if comparator.set_bottom_counter < 1024 || (comparator.set_bottom_counter & 0x3F) == 0x3F {
      // Update bounds.
      let mut bounds = XYZBounds::new();
      self
        .distance_shape
        .get_distance_bounds(&mut bounds, &ARC, comparator.bottom_distance)?;
      comparator.priority_queue_bounds = Some(bounds);
    }
    comparator.set_bottom_counter = comparator.set_bottom_counter.wrapping_add(1);
    Ok(())
  }

  fn compare_bottom<S>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    if doc > self.current_docs.doc_id() {
      self.current_docs.advance(doc)?;
    }
    if doc < self.current_docs.doc_id() {
      return Ok(CoreHelper::compare_f64(comparator.bottom_distance, f64::INFINITY).to_int());
    }

    let num_values = self.current_docs.doc_value_count()?;
    debug_assert!(num_values > 0);
    let mut cmp = -1;
    let encoder = comparator.planet_model.get_doc_value_encoder();
    for _ in 0..num_values {
      let encoded = self.current_docs.next_value()?;

      // Test the decoded point against the competitive bounds first.
      let x = encoder.decode_x_value(encoded);
      let y = encoder.decode_y_value(encoded);
      let z = encoder.decode_z_value(encoded);

      let bounds = comparator
        .priority_queue_bounds
        .as_ref()
        .ok_or_else(|| LuceneError::illegal_state("priority queue bounds have not been set"))?;
      let missing_bound =
        || LuceneError::illegal_state("incomplete XYZ bounds for the competitive distance");
      if x > bounds.get_maximum_x().ok_or_else(missing_bound)?
        || x < bounds.get_minimum_x().ok_or_else(missing_bound)?
        || y > bounds.get_maximum_y().ok_or_else(missing_bound)?
        || y < bounds.get_minimum_y().ok_or_else(missing_bound)?
        || z > bounds.get_maximum_z().ok_or_else(missing_bound)?
        || z < bounds.get_minimum_z().ok_or_else(missing_bound)?
      {
        continue;
      }

      cmp = cmp.max(
        CoreHelper::compare_f64(
          comparator.bottom_distance,
          self.distance_shape.compute_distance_xyz(&ARC, x, y, z)?,
        )
        .to_int(),
      );
    }
    Ok(cmp)
  }

  fn copy<S>(
    &mut self,
    slot: usize,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    comparator.values[slot] = self.compute_minimum_distance(doc, comparator)?;
    Ok(())
  }

  fn compare_top<S>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    // Compare the supplied paging value directly with the minimum arc distance.
    Ok(
      CoreHelper::compare_f64(
        comparator.top_value,
        self.compute_minimum_distance(doc, comparator)?,
      )
      .to_int(),
    )
  }

  type DocIdSetIteratorRef<'a>
    = DummyDISI
  where
    Self: 'a;
}

impl<DVS: SortedNumericDocValues, Shape: GeoDistanceShape>
  Geo3DPointDistanceLeafComparator<DVS, Shape>
{
  /// Takes the minimum arc distance across all values. Missing documents sort last.
  fn compute_minimum_distance(
    &mut self,
    doc: i32,
    comparator: &Geo3DPointDistanceComparator,
  ) -> Result<f64> {
    if doc > self.current_docs.doc_id() {
      self.current_docs.advance(doc)?;
    }
    let mut min_value = f64::INFINITY;
    if doc == self.current_docs.doc_id() {
      let num_values = self.current_docs.doc_value_count()?;
      let encoder = comparator.planet_model.get_doc_value_encoder();
      for _ in 0..num_values {
        let encoded = self.current_docs.next_value()?;
        let distance = self.distance_shape.compute_distance_xyz(
          &ARC,
          encoder.decode_x_value(encoded),
          encoder.decode_y_value(encoded),
          encoder.decode_z_value(encoded),
        )?;
        min_value = CoreHelper::min_f64(min_value, distance);
      }
    }
    Ok(min_value)
  }
}
