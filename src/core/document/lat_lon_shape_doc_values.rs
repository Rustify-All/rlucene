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
use crate::core::document::shape_doc_values::{Encoder, ShapeDocValues, ShapeDocValuesBase};
use crate::core::document::shape_field::DecodedTriangle;
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::point::Point;
use crate::core::geo::rectangle::Rectangle;
use crate::core::index::BytesRef;
use crate::core::util::access::ByteSource;
use crate::core::util::error::lucene_error::Result;

/// Binary doc values for geographic shapes.
/// Use [`LatLonShape`](crate::core::document::lat_lon_shape::LatLonShape) to construct these values.
pub struct LatLonShapeDocValues<B: ByteSource = Vec<u8>> {
  pub(super) base: ShapeDocValues<LatLonEncoder, B>,
  centroid: Point,
  bounding_box: Rectangle,
}

impl LatLonShapeDocValues {
  /// Constructs a shape doc value from a tessellation.
  pub(crate) fn from_tessellation(tessellation: Vec<DecodedTriangle>) -> Result<Self> {
    ShapeDocValues::from_tessellation(tessellation)
  }
}

impl<B: ByteSource> LatLonShapeDocValues<B> {
  /// Constructs a shape doc value from its serialized bytes.
  pub(crate) fn from_binary_value(binary_value: BytesRef<B>) -> Result<Self> {
    ShapeDocValues::from_binary_value(binary_value)
  }

  /// Returns the centroid of this shape.
  pub fn get_centroid(&self) -> &Point {
    ShapeDocValuesBase::get_centroid(self)
  }

  /// Returns the bounding box of this shape.
  pub fn get_bounding_box(&self) -> &Rectangle {
    ShapeDocValuesBase::get_bounding_box(self)
  }
}

impl<B: ByteSource> ShapeDocValuesBase<B> for LatLonShapeDocValues<B> {
  type Encoder = LatLonEncoder;
  type Centroid = Point;
  type BoundingBox = Rectangle;

  fn from_parts(
    base: ShapeDocValues<Self::Encoder, B>,
    centroid: Self::Centroid,
    bounding_box: Self::BoundingBox,
  ) -> Self {
    Self {
      base,
      centroid,
      bounding_box,
    }
  }

  fn base(&self) -> &ShapeDocValues<Self::Encoder, B> {
    &self.base
  }

  fn base_mut(&mut self) -> &mut ShapeDocValues<Self::Encoder, B> {
    &mut self.base
  }

  fn get_centroid(&self) -> &Self::Centroid {
    &self.centroid
  }

  fn get_bounding_box(&self) -> &Self::BoundingBox {
    &self.bounding_box
  }

  fn compute_centroid(base: &ShapeDocValues<Self::Encoder, B>) -> Result<Self::Centroid> {
    Point::new(
      Self::Encoder::decode_y(base.get_encoded_centroid_y()),
      Self::Encoder::decode_x(base.get_encoded_centroid_x()),
    )
  }

  fn compute_bounding_box(base: &ShapeDocValues<Self::Encoder, B>) -> Result<Self::BoundingBox> {
    Rectangle::new(
      Self::Encoder::decode_y(base.get_encoded_min_y()),
      Self::Encoder::decode_y(base.get_encoded_max_y()),
      Self::Encoder::decode_x(base.get_encoded_min_x()),
      Self::Encoder::decode_x(base.get_encoded_max_x()),
    )
  }
}

/// Longitude is the x axis and latitude the y axis.
#[derive(Clone, Copy)]
pub struct LatLonEncoder;

impl Encoder for LatLonEncoder {
  fn encode_x(x: f64) -> Result<i32> {
    GeoEncodingUtils::encode_longitude(x)
  }

  fn encode_y(y: f64) -> Result<i32> {
    GeoEncodingUtils::encode_latitude(y)
  }

  fn decode_x(encoded: i32) -> f64 {
    GeoEncodingUtils::decode_longitude(encoded)
  }

  fn decode_y(encoded: i32) -> f64 {
    GeoEncodingUtils::decode_latitude(encoded)
  }
}
