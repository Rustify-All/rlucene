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
use crate::core::document::fields::Fields;
use crate::core::document::lat_lon_shape_bounding_box_query::LatLonShapeBoundingBoxQuery;
use crate::core::document::lat_lon_shape_doc_values::LatLonShapeDocValues;
use crate::core::document::lat_lon_shape_doc_values_field::LatLonShapeDocValuesField;
use crate::core::document::lat_lon_shape_doc_values_query::LatLonShapeDocValuesQuery;
use crate::core::document::lat_lon_shape_query::LatLonShapeQuery;
use crate::core::document::shape_field::{
  DecodedTriangle, DecodedTriangleType, QueryRelation, ShapeField, Triangle, decode_triangle,
};
use crate::core::geo::circle::Circle;
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::lat_lon_geometry::{LatLonGeometry, LatLonGeometryEnum};
use crate::core::geo::line::Line;
use crate::core::geo::point::Point;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::rectangle::Rectangle;
use crate::core::geo::tessellator::Tessellator;
use crate::core::index::BytesRef;
use crate::core::index::indexable_field::IndexableField;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::query::Query;
use crate::core::util::CoreHelper;
use crate::core::util::access::ByteSource;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;

/// A geo shape utility type for indexing and searching GIS geometries whose vertices are
/// latitude, longitude values (in decimal degrees).
///
/// Use [`Self::create_indexable_fields_from_polygon`] to index a polygon, or
/// [`Self::create_indexable_fields_from_polygon_with_check_self_intersections`] to
/// check for self-intersections. Use [`Self::create_indexable_fields_from_line`]
/// for a linestring and [`Self::create_indexable_fields`] for a latitude, longitude point.
/// Query indexed shapes with [`Self::new_box_query`], [`Self::new_line_query`],
/// [`Self::new_polygon_query`], [`Self::new_point_query`], [`Self::new_distance_query`]
/// or [`Self::new_geometry_query`].
///
/// **WARNING**: Like [`LatLonPoint`](crate::core::document::lat_lon_point::LatLonPoint), vertex values are indexed with some loss of precision from
/// the original `f64` values (4.190951585769653E-8 for the latitude component and
/// 8.381903171539307E-8 for longitude).
///
/// See [`PointValues`](crate::core::index::point_values::PointValues).
pub struct LatLonShape;

impl LatLonShape {
  /// Creates indexable fields for a polygon.
  pub fn create_indexable_fields_from_polygon(
    field_name: &str,
    polygon: &Polygon,
  ) -> Result<Vec<Fields>> {
    Self::create_indexable_fields_from_polygon_with_check_self_intersections(
      field_name, polygon, false,
    )
  }

  /// Creates a polygon doc value directly from its geometry.
  pub fn create_doc_value_field_from_polygon(
    field_name: &str,
    polygon: &Polygon,
  ) -> Result<LatLonShapeDocValuesField> {
    Self::create_doc_value_field_from_polygon_with_check_self_intersections(
      field_name, polygon, false,
    )
  }

  /// Tessellates the polygon and emits one indexable field per triangle.
  /// Enable `check_self_intersections` for additional self-intersection
  /// checks during tessellation.
  pub fn create_indexable_fields_from_polygon_with_check_self_intersections(
    field_name: &str,
    polygon: &Polygon,
    check_self_intersections: bool,
  ) -> Result<Vec<Fields>> {
    // The tessellator does most of the indexing work.
    let tessellation = Tessellator::tessellate(polygon, check_self_intersections)?;
    let mut fields = Vec::with_capacity(tessellation.len());
    for triangle in &tessellation {
      fields.push(Triangle::from_tessellated_triangle(field_name, triangle)?.into());
    }
    Ok(fields)
  }

  /// Creates a polygon doc value, optionally checking for self-intersections.
  pub fn create_doc_value_field_from_polygon_with_check_self_intersections(
    field_name: &str,
    polygon: &Polygon,
    check_self_intersections: bool,
  ) -> Result<LatLonShapeDocValuesField> {
    let tessellation = Tessellator::tessellate(polygon, check_self_intersections)?;
    let mut triangles = Vec::with_capacity(tessellation.len());
    for t in &tessellation {
      let mut dt = DecodedTriangle {
        type_: DecodedTriangleType::Triangle,
        ..DecodedTriangle::new()
      };
      // The polygon doc values encoding in Lucene 10.1 uses edge 0 for both AB and BC.
      dt.set_values(
        t.get_encoded_x(0),
        t.get_encoded_y(0),
        t.is_edge_from_polygon(0),
        t.get_encoded_x(1),
        t.get_encoded_y(1),
        t.is_edge_from_polygon(0),
        t.get_encoded_x(2),
        t.get_encoded_y(2),
        t.is_edge_from_polygon(2),
      );
      triangles.push(dt);
    }
    LatLonShapeDocValuesField::from_tessellation(field_name, triangles)
  }

  /// Creates indexable fields for line geometry.
  pub fn create_indexable_fields_from_line(field_name: &str, line: &Line) -> Result<Vec<Fields>> {
    let num_points = line.num_points();
    let mut fields = Vec::with_capacity(num_points - 1);
    // Repeat the first endpoint as the third vertex to index each segment as A, B, A.
    let mut i = 0;
    let mut j = 1;
    while j < num_points {
      fields.push(
        Triangle::new(
          field_name,
          GeoEncodingUtils::encode_longitude(line.get_lon(i))?,
          GeoEncodingUtils::encode_latitude(line.get_lat(i))?,
          GeoEncodingUtils::encode_longitude(line.get_lon(j))?,
          GeoEncodingUtils::encode_latitude(line.get_lat(j))?,
          GeoEncodingUtils::encode_longitude(line.get_lon(i))?,
          GeoEncodingUtils::encode_latitude(line.get_lat(i))?,
        )?
        .into(),
      );
      i += 1;
      j += 1;
    }
    Ok(fields)
  }

  /// Creates a line doc value directly from its geometry.
  pub fn create_doc_value_field_from_line(
    field_name: &str,
    line: &Line,
  ) -> Result<LatLonShapeDocValuesField> {
    let num_points = line.num_points();
    let mut triangles = Vec::with_capacity(num_points - 1);
    // Store one degenerate triangle per segment, repeating the first endpoint.
    let mut i = 0;
    let mut j = 1;
    while j < num_points {
      let mut t = DecodedTriangle {
        type_: DecodedTriangleType::Line,
        ..DecodedTriangle::new()
      };
      t.set_values(
        GeoEncodingUtils::encode_longitude(line.get_lon(i))?,
        GeoEncodingUtils::encode_latitude(line.get_lat(i))?,
        true,
        GeoEncodingUtils::encode_longitude(line.get_lon(j))?,
        GeoEncodingUtils::encode_latitude(line.get_lat(j))?,
        true,
        GeoEncodingUtils::encode_longitude(line.get_lon(i))?,
        GeoEncodingUtils::encode_latitude(line.get_lat(i))?,
        true,
      );
      triangles.push(t);
      i += 1;
      j += 1;
    }
    LatLonShapeDocValuesField::from_tessellation(field_name, triangles)
  }

  /// Indexes a point as a single triangle with three identical vertices.
  pub fn create_indexable_fields(field_name: &str, lat: f64, lon: f64) -> Result<Vec<Fields>> {
    Ok(vec![
      Triangle::new(
        field_name,
        GeoEncodingUtils::encode_longitude(lon)?,
        GeoEncodingUtils::encode_latitude(lat)?,
        GeoEncodingUtils::encode_longitude(lon)?,
        GeoEncodingUtils::encode_latitude(lat)?,
        GeoEncodingUtils::encode_longitude(lon)?,
        GeoEncodingUtils::encode_latitude(lat)?,
      )?
      .into(),
    ])
  }

  /// Encodes the point as a single doc values entry with three identical vertices.
  pub fn create_doc_value_field(
    field_name: &str,
    lat: f64,
    lon: f64,
  ) -> Result<LatLonShapeDocValuesField> {
    let mut triangles = Vec::with_capacity(1);
    let mut t = DecodedTriangle {
      type_: DecodedTriangleType::Point,
      ..DecodedTriangle::new()
    };
    t.set_values(
      GeoEncodingUtils::encode_longitude(lon)?,
      GeoEncodingUtils::encode_latitude(lat)?,
      true,
      GeoEncodingUtils::encode_longitude(lon)?,
      GeoEncodingUtils::encode_latitude(lat)?,
      true,
      GeoEncodingUtils::encode_longitude(lon)?,
      GeoEncodingUtils::encode_latitude(lat)?,
      true,
    );
    triangles.push(t);
    LatLonShapeDocValuesField::from_tessellation(field_name, triangles)
  }

  /// Creates a shape doc values field from an existing encoded representation.
  pub fn create_doc_value_field_from_binary_value(
    field_name: &str,
    binary_value: BytesRef<Vec<u8>>,
  ) -> Result<LatLonShapeDocValuesField> {
    LatLonShapeDocValuesField::from_binary_value(field_name, binary_value)
  }

  /// Creates a shape doc values field from an existing tessellation.
  pub fn create_doc_value_field_from_tessellation(
    field_name: &str,
    tessellation: Vec<DecodedTriangle>,
  ) -> Result<LatLonShapeDocValuesField> {
    LatLonShapeDocValuesField::from_tessellation(field_name, tessellation)
  }

  /// Creates a geographic shape doc values field from indexed triangle fields.
  pub fn create_doc_value_field_from_indexable_fields(
    field_name: &str,
    indexable_fields: &[Fields],
  ) -> Result<LatLonShapeDocValuesField> {
    let mut tess = Vec::with_capacity(indexable_fields.len());
    let mut scratch = [0u8; 7 * ShapeField::BYTES];
    for field in indexable_fields {
      let br = field
        .binary_value()?
        .ok_or_else(|| LuceneError::illegal_state("expected a binary triangle field"))?;
      let br = br.as_bytes_ref();
      debug_assert_eq!(br.length, 7 * ShapeField::BYTES);
      CoreHelper::check_from_index_size(br.offset, scratch.len(), br.bytes.len())?;
      scratch.copy_from_slice(&br.bytes[br.offset..br.offset + 7 * ShapeField::BYTES]);
      let mut t = DecodedTriangle::new();
      decode_triangle(&scratch, &mut t)?;
      tess.push(t);
    }
    LatLonShapeDocValuesField::from_tessellation(field_name, tess)
  }

  /// Tests indexed shapes against a box that may cross the dateline.
  /// For `Contains`, a wrapped box becomes two required queries, one for
  /// each longitude interval.
  pub fn new_box_query(
    field: &str,
    query_relation: QueryRelation,
    min_latitude: f64,
    max_latitude: f64,
    min_longitude: f64,
    max_longitude: f64,
  ) -> Result<Query> {
    if query_relation == QueryRelation::Contains && min_longitude > max_longitude {
      let mut builder = Builder::new();
      // An out-of-range endpoint can make a split recurse on the same interval.
      // Check each endpoint before descending into its half to avoid a Rust stack overflow.
      GeoUtils::check_longitude(min_longitude)?;
      builder.add(
        Self::new_box_query(
          field,
          query_relation,
          min_latitude,
          max_latitude,
          min_longitude,
          GeoUtils::MAX_LON_INCL,
        )?,
        Occur::Must,
      )?;
      GeoUtils::check_longitude(max_longitude)?;
      builder.add(
        Self::new_box_query(
          field,
          query_relation,
          min_latitude,
          max_latitude,
          GeoUtils::MIN_LON_INCL,
          max_longitude,
        )?,
        Occur::Must,
      )?;
      return Ok(builder.build().into());
    }
    let rectangle = Rectangle::new(min_latitude, max_latitude, min_longitude, max_longitude)?;
    Ok(LatLonShapeBoundingBoxQuery::new(field.to_string(), query_relation, rectangle)?.into())
  }

  /// Tests a box against binary shape doc values for `Intersects`, `Within`
  /// or `Disjoint`. A `Contains` query on a box crossing the dateline uses
  /// two required [`Self::new_box_query`] clauses and therefore needs indexed
  /// shapes. Other `Contains` boxes return an error.
  pub fn new_slow_doc_values_box_query(
    field: &str,
    query_relation: QueryRelation,
    min_latitude: f64,
    max_latitude: f64,
    min_longitude: f64,
    max_longitude: f64,
  ) -> Result<Query> {
    if query_relation == QueryRelation::Contains && min_longitude > max_longitude {
      let mut builder = Builder::new();
      builder.add(
        Self::new_box_query(
          field,
          query_relation,
          min_latitude,
          max_latitude,
          min_longitude,
          GeoUtils::MAX_LON_INCL,
        )?,
        Occur::Must,
      )?;
      builder.add(
        Self::new_box_query(
          field,
          query_relation,
          min_latitude,
          max_latitude,
          GeoUtils::MIN_LON_INCL,
          max_longitude,
        )?,
        Occur::Must,
      )?;
      return Ok(builder.build().into());
    }
    Ok(
      LatLonShapeDocValuesQuery::new(
        field.to_string(),
        query_relation,
        vec![Rectangle::new(min_latitude, max_latitude, min_longitude, max_longitude)?.into()],
      )?
      .into(),
    )
  }

  /// Matches indexed shapes against one or more lines. Lines must not cross
  /// the dateline and `Within` is unsupported for line queries.
  pub fn new_line_query<I>(field: &str, query_relation: QueryRelation, lines: I) -> Result<Query>
  where
    I: IntoIterator<Item = Line>,
  {
    Self::new_geometry_query(field, query_relation, lines)
  }

  /// Matches indexed shapes against one or more polygons. Polygons cannot cross the dateline.
  pub fn new_polygon_query<I>(
    field: &str,
    query_relation: QueryRelation,
    polygons: I,
  ) -> Result<Query>
  where
    I: IntoIterator<Item = Polygon>,
  {
    Self::new_geometry_query(field, query_relation, polygons)
  }

  /// Matches indexed shapes against points supplied as `[latitude, longitude]` pairs.
  pub fn new_point_query(
    field: &str,
    query_relation: QueryRelation,
    points: &[[f64; 2]],
  ) -> Result<Query> {
    let mut point_array = Vec::with_capacity(points.len());
    for point in points {
      point_array.push(Point::new(point[0], point[1])?);
    }
    Self::new_geometry_query(field, query_relation, point_array)
  }

  /// Matches indexed shapes against one or more circles.
  pub fn new_distance_query<I>(
    field: &str,
    query_relation: QueryRelation,
    circle: I,
  ) -> Result<Query>
  where
    I: IntoIterator<Item = Circle>,
  {
    Self::new_geometry_query(field, query_relation, circle)
  }

  /// Tests indexed shapes against the supplied geometries using [`QueryRelation`].
  /// A single rectangle uses [`Self::new_box_query`]. For `Contains` with multiple
  /// geometries, each geometry is required and the result has a constant score.
  /// A `Within` query with a line returns an error.
  #[allow(clippy::collapsible_else_if)]
  pub fn new_geometry_query<T, I>(
    field: &str,
    query_relation: QueryRelation,
    lat_lon_geometries: I,
  ) -> Result<Query>
  where
    T: LatLonGeometry + Into<LatLonGeometryEnum>,
    I: IntoIterator<Item = T>,
  {
    let lat_lon_geometries: Vec<LatLonGeometryEnum> =
      lat_lon_geometries.into_iter().map(Into::into).collect();
    if lat_lon_geometries.len() == 1 {
      let geometry = &lat_lon_geometries[0];
      if let LatLonGeometryEnum::Rectangle(rect) = geometry {
        Self::new_box_query(
          field,
          query_relation,
          rect.min_lat,
          rect.max_lat,
          rect.min_lon,
          rect.max_lon,
        )
      } else {
        Ok(LatLonShapeQuery::new(field.to_string(), query_relation, lat_lon_geometries)?.into())
      }
    } else {
      if query_relation == QueryRelation::Contains {
        Self::make_contains_geometry_query(field, lat_lon_geometries)
      } else {
        Ok(LatLonShapeQuery::new(field.to_string(), query_relation, lat_lon_geometries)?.into())
      }
    }
  }

  /// Reads the encoded shape doc value, preserving the backing byte source.
  pub fn create_lat_lon_shape_doc_values<B>(
    bytes_ref: BytesRef<B>,
  ) -> Result<LatLonShapeDocValues<B>>
  where
    B: ByteSource,
  {
    LatLonShapeDocValues::from_binary_value(bytes_ref)
  }

  fn make_contains_geometry_query(
    field: &str,
    lat_lon_geometries: Vec<LatLonGeometryEnum>,
  ) -> Result<Query> {
    let mut builder = Builder::new();
    for geometry in lat_lon_geometries {
      if let LatLonGeometryEnum::Rectangle(rect) = geometry {
        // This handles rectangles across the dateline.
        builder.add(
          Self::new_box_query(
            field,
            QueryRelation::Contains,
            rect.min_lat,
            rect.max_lat,
            rect.min_lon,
            rect.max_lon,
          )?,
          Occur::Must,
        )?;
      } else {
        builder.add(
          LatLonShapeQuery::new(field.to_string(), QueryRelation::Contains, vec![geometry])?,
          Occur::Must,
        )?;
      }
    }
    Ok(ConstantScoreQuery::new(builder.build()).into())
  }
}
