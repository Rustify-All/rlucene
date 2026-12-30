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
use crate::core::document::lat_lon_shape_doc_values::LatLonShapeDocValues;
use crate::core::document::shape_doc_values_field::{ShapeDocValuesField, ShapeDocValuesFieldBase};
use crate::core::document::shape_field::DecodedTriangle;
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::point::Point;
use crate::core::geo::rectangle::Rectangle;
use crate::core::index::BytesRef;
use crate::core::util::error::lucene_error::Result;

/// A binary doc values field for geographic geometries.
///
/// Use [`LatLonShape`](crate::core::document::lat_lon_shape::LatLonShape) to create this field
/// from a polygon, a line, a point, a tessellation, or an existing encoding.
/// Coordinates are quantized to the same precision as indexed geographic shapes.
pub struct LatLonShapeDocValuesField {
  pub(super) base: ShapeDocValuesField<LatLonShapeDocValues>,
}

impl LatLonShapeDocValuesField {
  /// Constructs a field from a pre-tessellated geometry.
  pub(crate) fn from_tessellation(name: &str, tessellation: Vec<DecodedTriangle>) -> Result<Self> {
    Ok(Self {
      base: ShapeDocValuesField::new(name, LatLonShapeDocValues::from_tessellation(tessellation)?),
    })
  }

  /// Creates a field from a serialized value.
  pub(crate) fn from_binary_value(name: &str, binary_value: BytesRef<Vec<u8>>) -> Result<Self> {
    Ok(Self {
      base: ShapeDocValuesField::new(name, LatLonShapeDocValues::from_binary_value(binary_value)?),
    })
  }

  /// Borrows the centroid computed when the field was constructed.
  pub fn get_centroid(&self) -> &Point {
    ShapeDocValuesFieldBase::get_centroid(self)
  }

  /// Borrows the bounding box computed when the field was constructed.
  pub fn get_bounding_box(&self) -> &Rectangle {
    ShapeDocValuesFieldBase::get_bounding_box(self)
  }
}

impl ShapeDocValuesFieldBase for LatLonShapeDocValuesField {
  type Centroid = Point;
  type BoundingBox = Rectangle;

  fn get_centroid(&self) -> &Self::Centroid {
    self.base.shape_doc_values.get_centroid()
  }

  fn get_bounding_box(&self) -> &Self::BoundingBox {
    self.base.shape_doc_values.get_bounding_box()
  }

  fn decode_x(&self, encoded: i32) -> f64 {
    GeoEncodingUtils::decode_longitude(encoded)
  }

  fn decode_y(&self, encoded: i32) -> f64 {
    GeoEncodingUtils::decode_latitude(encoded)
  }
}
