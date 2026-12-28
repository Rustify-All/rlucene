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
use crate::core::document::shape_field::{
  DecodedTriangle, DecodedTriangleType, QueryRelation, ShapeField, decode_triangle,
};
use crate::core::document::spatial_query::{
  EncodedRectangle, SpatialQuery, SpatialQueryBase, SpatialVisitor, SpatialWeight,
};
use crate::core::geo::component2d::WithinRelation;
use crate::core::geo::geo_encoding_utils::{GeoEncodingUtils, MAX_LON_ENCODED, MIN_LON_ENCODED};
use crate::core::geo::geometry::Geometry;
use crate::core::geo::lat_lon_geometry::{self, LatLonGeometryType};
use crate::core::geo::rectangle::Rectangle;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::point_values::Relation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryBase;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::array_util::{ByteArrayComparator, U32byteArrayComparator};
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Finds all previously indexed geo shapes that intersect the specified bounding box.
///
/// Each document must be indexed using the fields created by
/// [`LatLonShape`](crate::core::document::lat_lon_shape::LatLonShape).
pub type LatLonShapeBoundingBoxQuery = SpatialQuery<Rectangle, LatLonShapeBoundingBoxSpatial>;

#[derive(Clone)]
pub struct LatLonShapeBoundingBoxSpatial {
  query_relation: QueryRelation,
  _query_component2d: Arc<LatLonGeometryType<<Rectangle as Geometry>::Component2D>>,
  rectangle: Rectangle,
}

impl LatLonShapeBoundingBoxQuery {
  pub(crate) fn new(
    field: String,
    query_relation: QueryRelation,
    rectangle: Rectangle,
  ) -> Result<Self> {
    SpatialQuery::from_geometries(field, query_relation, [rectangle.clone()], |geometries| {
      Ok(LatLonShapeBoundingBoxSpatial {
        query_relation,
        _query_component2d: Arc::new(Self::create_component2d(geometries)?),
        rectangle,
      })
    })
  }

  fn create_component2d(
    geometries: &[Rectangle],
  ) -> Result<LatLonGeometryType<<Rectangle as Geometry>::Component2D>> {
    // TODO: this isn't actually used by the query so maybe we can just return null?
    lat_lon_geometry::create(std::slice::from_ref(&geometries[0]))
  }
}

impl SpatialQueryBase for LatLonShapeBoundingBoxSpatial {
  const QUERY_NAME: &'static str = "LatLonShapeBoundingBoxQuery";
  type SpatialVisitor = SpatialVisitorImpl;

  fn get_spatial_visitor(&self) -> Result<Self::SpatialVisitor> {
    let encoded_rectangle = EncodedLatLonRectangle::new(
      self.rectangle.min_lat,
      self.rectangle.max_lat,
      self.rectangle.min_lon,
      self.rectangle.max_lon,
    )?;
    Ok(SpatialVisitorImpl {
      query_relation: self.query_relation,
      encoded_rectangle,
    })
  }

  fn equals_to<G: Geometry>(query: &SpatialQuery<G, Self>, other: &SpatialQuery<G, Self>) -> bool {
    query.sub.rectangle == other.sub.rectangle
  }

  fn hash_code<G: Geometry, H: Hasher>(query: &SpatialQuery<G, Self>, state: &mut H) {
    query.sub.rectangle.hash(state);
  }
}

// Leaf scorers share this visitor. Keep each predicate's scratch triangle on the stack
// so concurrent decoders never update the same triangle.
pub struct SpatialVisitorImpl {
  query_relation: QueryRelation,
  encoded_rectangle: EncodedLatLonRectangle,
}

impl SpatialVisitor for SpatialVisitorImpl {
  fn relate(&self, min_triangle: &[u8], max_triangle: &[u8]) -> Result<Relation> {
    if self.query_relation == QueryRelation::Intersects
      || self.query_relation == QueryRelation::Disjoint
    {
      return Ok(self.encoded_rectangle.intersect_range_bbox(
        ShapeField::BYTES,
        0,
        min_triangle,
        3 * ShapeField::BYTES,
        2 * ShapeField::BYTES,
        max_triangle,
      ));
    }
    Ok(self.encoded_rectangle.relate_range_bbox(
      ShapeField::BYTES,
      0,
      min_triangle,
      3 * ShapeField::BYTES,
      2 * ShapeField::BYTES,
      max_triangle,
    ))
  }

  fn intersects(&self, triangle: &[u8]) -> Result<bool> {
    let mut scratch_triangle = DecodedTriangle::new();
    decode_triangle(triangle, &mut scratch_triangle)?;
    let encoded_rectangle = &self.encoded_rectangle.base;
    Ok(match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        encoded_rectangle.contains(scratch_triangle.a_x, scratch_triangle.a_y)
      },
      DecodedTriangleType::Line => {
        let a_y = scratch_triangle.a_y;
        let a_x = scratch_triangle.a_x;
        let b_y = scratch_triangle.b_y;
        let b_x = scratch_triangle.b_x;
        encoded_rectangle.intersects_line(a_x, a_y, b_x, b_y)
      },
      DecodedTriangleType::Triangle => {
        let a_y = scratch_triangle.a_y;
        let a_x = scratch_triangle.a_x;
        let b_y = scratch_triangle.b_y;
        let b_x = scratch_triangle.b_x;
        let c_y = scratch_triangle.c_y;
        let c_x = scratch_triangle.c_x;
        encoded_rectangle.intersects_triangle(a_x, a_y, b_x, b_y, c_x, c_y)
      },
    })
  }

  fn within(&self, triangle: &[u8]) -> Result<bool> {
    let mut scratch_triangle = DecodedTriangle::new();
    decode_triangle(triangle, &mut scratch_triangle)?;
    let encoded_rectangle = &self.encoded_rectangle.base;
    Ok(match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        encoded_rectangle.contains(scratch_triangle.a_x, scratch_triangle.a_y)
      },
      DecodedTriangleType::Line => {
        let a_y = scratch_triangle.a_y;
        let a_x = scratch_triangle.a_x;
        let b_y = scratch_triangle.b_y;
        let b_x = scratch_triangle.b_x;
        encoded_rectangle.contains_line(a_x, a_y, b_x, b_y)
      },
      DecodedTriangleType::Triangle => {
        let a_y = scratch_triangle.a_y;
        let a_x = scratch_triangle.a_x;
        let b_y = scratch_triangle.b_y;
        let b_x = scratch_triangle.b_x;
        let c_y = scratch_triangle.c_y;
        let c_x = scratch_triangle.c_x;
        encoded_rectangle.contains_triangle(a_x, a_y, b_x, b_y, c_x, c_y)
      },
    })
  }

  fn check_contains(&self) -> Result<()> {
    if self.encoded_rectangle.crosses_dateline() {
      return Err(LuceneError::illegal_argument(
        "withinTriangle is not supported for rectangles crossing the date line",
      ));
    }
    Ok(())
  }

  fn contains(&self, triangle: &[u8]) -> Result<WithinRelation> {
    let mut scratch_triangle = DecodedTriangle::new();
    // decode indexed triangle
    decode_triangle(triangle, &mut scratch_triangle)?;
    let encoded_rectangle = &self.encoded_rectangle.base;
    Ok(match scratch_triangle.type_ {
      DecodedTriangleType::Point => {
        if encoded_rectangle.contains(scratch_triangle.a_x, scratch_triangle.a_y) {
          WithinRelation::NotWithin
        } else {
          WithinRelation::Disjoint
        }
      },
      DecodedTriangleType::Line => encoded_rectangle.within_line(
        scratch_triangle.a_x,
        scratch_triangle.a_y,
        scratch_triangle.ab,
        scratch_triangle.b_x,
        scratch_triangle.b_y,
      ),
      DecodedTriangleType::Triangle => encoded_rectangle.within_triangle(
        scratch_triangle.a_x,
        scratch_triangle.a_y,
        scratch_triangle.ab,
        scratch_triangle.b_x,
        scratch_triangle.b_y,
        scratch_triangle.bc,
        scratch_triangle.c_x,
        scratch_triangle.c_y,
        scratch_triangle.ca,
      ),
    })
  }
}

impl QueryBase for LatLonShapeBoundingBoxQuery {
  type Weight<IRC, SIM>
    = SpatialWeight<Rectangle, LatLonShapeBoundingBoxSpatial>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    let mut sb = String::new();
    sb.push_str(LatLonShapeBoundingBoxSpatial::QUERY_NAME);
    sb.push(':');
    if self.field != field {
      sb.push_str(" field=");
      sb.push_str(&self.field);
      sb.push(':');
    }
    sb.push_str(&self.sub.rectangle.to_string());
    Ok(sb)
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.inner_create_weight(searcher, score_mode, boost)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    SpatialQuery::visit(self, visitor, self.into())
  }
}

/// Holds spatial logic for a bounding box that works in the encoded space.
struct EncodedLatLonRectangle {
  base: EncodedRectangle,
  bbox: [u8; 4 * BYTES],
  west: Option<[u8; 4 * BYTES]>,
}

const BYTES: usize = BitUtil::INT_BYTES;

impl EncodedLatLonRectangle {
  fn new(min_lat: f64, max_lat: f64, min_lon: f64, max_lon: f64) -> Result<Self> {
    let base = EncodedRectangle::new(
      GeoEncodingUtils::encode_longitude_ceil(Self::validate_min_lon(min_lon, max_lon))?,
      GeoEncodingUtils::encode_longitude(max_lon)?,
      GeoEncodingUtils::encode_latitude_ceil(min_lat)?,
      GeoEncodingUtils::encode_latitude(max_lat)?,
      Self::validate_min_lon(min_lon, max_lon) > max_lon,
    );
    let mut bbox = [0; 4 * BYTES];
    let mut west = None;
    if base.wraps_coordinate_system {
      // crossing dateline is split into east/west boxes
      let west_box = west.insert([0; 4 * BYTES]);
      Self::encode(
        *MIN_LON_ENCODED,
        base.max_x,
        base.min_y,
        base.max_y,
        west_box,
      );
      Self::encode(
        base.min_x,
        *MAX_LON_ENCODED,
        base.min_y,
        base.max_y,
        &mut bbox,
      );
    } else {
      Self::encode(base.min_x, base.max_x, base.min_y, base.max_y, &mut bbox);
    }
    Ok(Self { base, bbox, west })
  }

  /// Returns a valid minLon (-180) if the bbox splits the dateline.
  fn validate_min_lon(min_lon: f64, max_lon: f64) -> f64 {
    if min_lon == 180.0 && min_lon > max_lon {
      return -180.0;
    }
    min_lon
  }

  /// Encodes a bounding box into the provided byte array.
  fn encode(min_x: i32, max_x: i32, min_y: i32, max_y: i32, b: &mut [u8; 4 * BYTES]) {
    NumericUtils::int_to_sortable_bytes(min_y, b, 0);
    NumericUtils::int_to_sortable_bytes(min_x, b, BYTES);
    NumericUtils::int_to_sortable_bytes(max_y, b, 2 * BYTES);
    NumericUtils::int_to_sortable_bytes(max_x, b, 3 * BYTES);
  }

  fn crosses_dateline(&self) -> bool {
    self.base.wraps_coordinate_system
  }

  /// Compares this to a provided range bounding box.
  fn relate_range_bbox(
    &self,
    min_x_offset: usize,
    min_y_offset: usize,
    min_triangle: &[u8],
    max_x_offset: usize,
    max_y_offset: usize,
    max_triangle: &[u8],
  ) -> Relation {
    let east_relation = self.compare_bbox_to_range_bbox(
      &self.bbox,
      min_x_offset,
      min_y_offset,
      min_triangle,
      max_x_offset,
      max_y_offset,
      max_triangle,
    );
    if self.crosses_dateline() && east_relation == Relation::CellOutsideQuery {
      return self.compare_bbox_to_range_bbox(
        expect_invariant!(
          self.west.as_ref(),
          "a dateline-crossing rectangle has a western box"
        ),
        min_x_offset,
        min_y_offset,
        min_triangle,
        max_x_offset,
        max_y_offset,
        max_triangle,
      );
    }
    east_relation
  }

  /// Intersects this with a provided range bounding box.
  fn intersect_range_bbox(
    &self,
    min_x_offset: usize,
    min_y_offset: usize,
    min_triangle: &[u8],
    max_x_offset: usize,
    max_y_offset: usize,
    max_triangle: &[u8],
  ) -> Relation {
    let east_relation = self.intersect_bbox_with_range_bbox(
      &self.bbox,
      min_x_offset,
      min_y_offset,
      min_triangle,
      max_x_offset,
      max_y_offset,
      max_triangle,
    );
    if self.crosses_dateline() && east_relation == Relation::CellOutsideQuery {
      return self.intersect_bbox_with_range_bbox(
        expect_invariant!(
          self.west.as_ref(),
          "a dateline-crossing rectangle has a western box"
        ),
        min_x_offset,
        min_y_offset,
        min_triangle,
        max_x_offset,
        max_y_offset,
        max_triangle,
      );
    }
    east_relation
  }

  /// Compares a bbox with a range of triangles (just the bbox of the triangle collection).
  #[allow(clippy::too_many_arguments)]
  fn compare_bbox_to_range_bbox(
    &self,
    bbox: &[u8],
    min_x_offset: usize,
    min_y_offset: usize,
    min_triangle: &[u8],
    max_x_offset: usize,
    max_y_offset: usize,
    max_triangle: &[u8],
  ) -> Relation {
    // check bounding box (DISJOINT)
    if self.disjoint(
      bbox,
      min_x_offset,
      min_y_offset,
      min_triangle,
      max_x_offset,
      max_y_offset,
      max_triangle,
    ) {
      return Relation::CellOutsideQuery;
    }

    if U32byteArrayComparator.compare(min_triangle, min_x_offset, bbox, BYTES) >= 0
      && U32byteArrayComparator.compare(max_triangle, max_x_offset, bbox, 3 * BYTES) <= 0
      && U32byteArrayComparator.compare(min_triangle, min_y_offset, bbox, 0) >= 0
      && U32byteArrayComparator.compare(max_triangle, max_y_offset, bbox, 2 * BYTES) <= 0
    {
      return Relation::CellInsideQuery;
    }

    Relation::CellCrossesQuery
  }

  /// Compares a bbox with a range of triangles (just the bbox of the triangle collection)
  /// for intersection.
  #[allow(clippy::too_many_arguments)]
  fn intersect_bbox_with_range_bbox(
    &self,
    bbox: &[u8],
    min_x_offset: usize,
    min_y_offset: usize,
    min_triangle: &[u8],
    max_x_offset: usize,
    max_y_offset: usize,
    max_triangle: &[u8],
  ) -> Relation {
    // check bounding box (DISJOINT)
    if self.disjoint(
      bbox,
      min_x_offset,
      min_y_offset,
      min_triangle,
      max_x_offset,
      max_y_offset,
      max_triangle,
    ) {
      return Relation::CellOutsideQuery;
    }

    if U32byteArrayComparator.compare(min_triangle, min_x_offset, bbox, BYTES) >= 0
      && U32byteArrayComparator.compare(min_triangle, min_y_offset, bbox, 0) >= 0
    {
      if U32byteArrayComparator.compare(max_triangle, min_x_offset, bbox, 3 * BYTES) <= 0
        && U32byteArrayComparator.compare(max_triangle, max_y_offset, bbox, 2 * BYTES) <= 0
      {
        return Relation::CellInsideQuery;
      }
      if U32byteArrayComparator.compare(max_triangle, max_x_offset, bbox, 3 * BYTES) <= 0
        && U32byteArrayComparator.compare(max_triangle, min_y_offset, bbox, 2 * BYTES) <= 0
      {
        return Relation::CellInsideQuery;
      }
    }

    if U32byteArrayComparator.compare(max_triangle, max_x_offset, bbox, 3 * BYTES) <= 0
      && U32byteArrayComparator.compare(max_triangle, max_y_offset, bbox, 2 * BYTES) <= 0
    {
      if U32byteArrayComparator.compare(min_triangle, min_x_offset, bbox, BYTES) >= 0
        && U32byteArrayComparator.compare(min_triangle, max_y_offset, bbox, 0) >= 0
      {
        return Relation::CellInsideQuery;
      }
      if U32byteArrayComparator.compare(min_triangle, max_x_offset, bbox, BYTES) >= 0
        && U32byteArrayComparator.compare(min_triangle, min_y_offset, bbox, 0) >= 0
      {
        return Relation::CellInsideQuery;
      }
    }

    Relation::CellCrossesQuery
  }

  /// Checks if a bbox is disjoint with a range of triangles.
  #[allow(clippy::too_many_arguments)]
  fn disjoint(
    &self,
    bbox: &[u8],
    min_x_offset: usize,
    min_y_offset: usize,
    min_triangle: &[u8],
    max_x_offset: usize,
    max_y_offset: usize,
    max_triangle: &[u8],
  ) -> bool {
    U32byteArrayComparator.compare(min_triangle, min_x_offset, bbox, 3 * BYTES) > 0
      || U32byteArrayComparator.compare(max_triangle, max_x_offset, bbox, BYTES) < 0
      || U32byteArrayComparator.compare(min_triangle, min_y_offset, bbox, 2 * BYTES) > 0
      || U32byteArrayComparator.compare(max_triangle, max_y_offset, bbox, 0) < 0
  }
}

impl Accountable for LatLonShapeBoundingBoxQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
