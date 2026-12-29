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
use super::geo_3d_point::Geo3DPoint;
use super::geo_3d_util::Geo3DUtil;
use super::geom::geo_area::{self, GeoArea};
use super::geom::geo_area_factory::GeoAreaFactory;
use super::geom::geo_shape::GeoShape;
use super::geom::xyz_bounds::XYZBounds;
use crate::core::index::point_values::{IntersectVisitor, Relation};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::doc_id_set_builder::DocIdSetBuilder;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use std::sync::Arc;

/// Collects points inside a shape while walking the three-dimensional BKD tree.
pub(crate) struct PointInShapeIntersectVisitor<'a, S: GeoShape> {
  hits: &'a mut DocIdSetBuilder,
  shape: &'a S,
  minimum_x: f64,
  maximum_x: f64,
  minimum_y: f64,
  maximum_y: f64,
  minimum_z: f64,
  maximum_z: f64,
}

impl<'a, S: GeoShape> PointInShapeIntersectVisitor<'a, S> {
  /// Round all six bounds outwards so encoded points on the boundary remain candidates.
  pub(crate) fn new(
    hits: &'a mut DocIdSetBuilder,
    shape: &'a S,
    bounds: &XYZBounds,
  ) -> Result<Self> {
    let doc_value_encoder = shape.get_planet_model().get_doc_value_encoder();
    let missing_bound = || LuceneError::illegal_state("Shape has no XYZ bounds");
    Ok(Self {
      hits,
      shape,
      minimum_x: doc_value_encoder.round_down_x(bounds.get_minimum_x().ok_or_else(missing_bound)?),
      maximum_x: doc_value_encoder.round_up_x(bounds.get_maximum_x().ok_or_else(missing_bound)?),
      minimum_y: doc_value_encoder.round_down_y(bounds.get_minimum_y().ok_or_else(missing_bound)?),
      maximum_y: doc_value_encoder.round_up_y(bounds.get_maximum_y().ok_or_else(missing_bound)?),
      minimum_z: doc_value_encoder.round_down_z(bounds.get_minimum_z().ok_or_else(missing_bound)?),
      maximum_z: doc_value_encoder.round_up_z(bounds.get_maximum_z().ok_or_else(missing_bound)?),
    })
  }
}

impl<S: GeoShape> IntersectVisitor for PointInShapeIntersectVisitor<'_, S> {
  // Reserve the whole batch once. Both visit methods add to the same buffer or bit set.
  fn grow(&mut self, count: usize) -> Result<()> {
    self.hits.grow(count)
  }

  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.hits.add_doc(doc_id)
  }

  fn visit_with_iterator<I: DocIdSetIterator>(&mut self, iterator: &mut I) -> Result<()> {
    self.hits.bulk_add_disi(iterator)
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    debug_assert_eq!(packed_value.len(), 12);
    let planet_model = self.shape.get_planet_model();
    let x = Geo3DPoint::decode_dimension(packed_value, 0, planet_model);
    let y = Geo3DPoint::decode_dimension(packed_value, BitUtil::INT_BYTES, planet_model);
    let z = Geo3DPoint::decode_dimension(packed_value, 2 * BitUtil::INT_BYTES, planet_model);
    if x >= self.minimum_x
      && x <= self.maximum_x
      && y >= self.minimum_y
      && y <= self.maximum_y
      && z >= self.minimum_z
      && z <= self.maximum_z
      && self.shape.is_within(x, y, z)?
    {
      self.hits.add_doc(doc_id)?;
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    // Each cell bound is inclusive in the quantized 32-bit coordinate space.
    // Extend both ends to cover every 64-bit value that can encode to either
    // boundary. The upper limit is just below the start of the next bucket.
    let planet_model = self.shape.get_planet_model();
    let x_min = Geo3DUtil::decode_value_floor(
      NumericUtils::sortable_bytes_to_int(min_packed_value, 0),
      planet_model,
    );
    let x_max = Geo3DUtil::decode_value_ceil(
      NumericUtils::sortable_bytes_to_int(max_packed_value, 0),
      planet_model,
    );
    let y_min = Geo3DUtil::decode_value_floor(
      NumericUtils::sortable_bytes_to_int(min_packed_value, BitUtil::INT_BYTES),
      planet_model,
    );
    let y_max = Geo3DUtil::decode_value_ceil(
      NumericUtils::sortable_bytes_to_int(max_packed_value, BitUtil::INT_BYTES),
      planet_model,
    );
    let z_min = Geo3DUtil::decode_value_floor(
      NumericUtils::sortable_bytes_to_int(min_packed_value, 2 * BitUtil::INT_BYTES),
      planet_model,
    );
    let z_max = Geo3DUtil::decode_value_ceil(
      NumericUtils::sortable_bytes_to_int(max_packed_value, 2 * BitUtil::INT_BYTES),
      planet_model,
    );
    debug_assert!(x_min <= x_max);
    debug_assert!(y_min <= y_max);
    debug_assert!(z_min <= z_max);
    // Check the bounds first. If the cell contains the entire shape, individual
    // points in the cell may still fall outside the shape.
    if self.minimum_x >= x_min
      && self.maximum_x <= x_max
      && self.minimum_y >= y_min
      && self.maximum_y <= y_max
      && self.minimum_z >= z_min
      && self.maximum_z <= z_max
    {
      return Ok(Relation::CellCrossesQuery);
    }
    // The quick bounds check failed. Compute the relationship to the cell's XYZ solid.
    let xyz_solid = GeoAreaFactory::make_geo_area_xyz(
      Arc::clone(planet_model),
      x_min,
      x_max,
      y_min,
      y_max,
      z_min,
      z_max,
    )?;
    Ok(match xyz_solid.get_relationship(self.shape)? {
      // Shape fully contains the cell.
      geo_area::CONTAINS => Relation::CellInsideQuery,
      // The shape and the cell overlap, but neither contains the other.
      geo_area::OVERLAPS => Relation::CellCrossesQuery,
      // Cell fully contains the shape.
      geo_area::WITHIN => Relation::CellCrossesQuery,
      // They do not overlap at all.
      geo_area::DISJOINT => Relation::CellOutsideQuery,
      other => {
        debug_assert!(false, "unexpected area relation {other}");
        Relation::CellCrossesQuery
      },
    })
  }
}
