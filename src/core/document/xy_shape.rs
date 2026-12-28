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
use crate::core::document::shape_field::{QueryRelation, Triangle};
use crate::core::document::xy_shape_query::XYShapeQuery;
use crate::core::geo::tessellator::Tessellator;
use crate::core::geo::xy_circle::XYCircle;
use crate::core::geo::xy_encoding_utils::XYEncodingUtils;
use crate::core::geo::xy_geometry::{XYGeometry, XYGeometryEnum};
use crate::core::geo::xy_line::XYLine;
use crate::core::geo::xy_point::XYPoint;
use crate::core::geo::xy_polygon::XYPolygon;
use crate::core::geo::xy_rectangle::XYRectangle;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::Result;

/// Indexes and searches Cartesian geometries with unitless x and y coordinates.
///
/// Use [`Self::create_indexable_fields_from_polygon`] to index a polygon, or
/// [`Self::create_indexable_fields_from_polygon_with_check_self_intersections`] to check
/// for self-intersections during tessellation. Use [`Self::create_indexable_fields_from_line`]
/// for a linestring and [`Self::create_indexable_fields`] for an x, y point.
///
/// [`Self::new_box_query`], [`Self::new_line_query`] and [`Self::new_polygon_query`] match
/// indexed shapes using the specified [`QueryRelation`]. [`Self::new_geometry_query`]
/// accepts one or more [`XYGeometry`] values.
///
/// **Warning** — As with [`LatLonPoint`](crate::core::document::lat_lon_point::LatLonPoint),
/// original `f64` vertex coordinates can lose precision. Cartesian coordinates are
/// converted to `f32` before indexing.
///
/// See [`PointValues`](crate::core::index::point_values::PointValues).
pub struct XYShape;

impl XYShape {
  /// Creates indexable fields for a Cartesian polygon.
  pub fn create_indexable_fields_from_polygon(
    field_name: &str,
    polygon: &XYPolygon,
  ) -> Result<Vec<Fields>> {
    Self::create_indexable_fields_from_polygon_with_check_self_intersections(
      field_name, polygon, false,
    )
  }

  /// Creates indexable fields for a polygon. Enabling `check_self_intersections` checks
  /// polygon validity at a small additional cost.
  pub fn create_indexable_fields_from_polygon_with_check_self_intersections(
    field_name: &str,
    polygon: &XYPolygon,
    check_self_intersections: bool,
  ) -> Result<Vec<Fields>> {
    let tessellation = Tessellator::tessellate_xy(polygon, check_self_intersections)?;
    let mut fields = Vec::with_capacity(tessellation.len());
    for triangle in &tessellation {
      fields.push(Triangle::from_tessellated_triangle(field_name, triangle)?.into());
    }
    Ok(fields)
  }

  /// Creates indexable fields for line geometry.
  pub fn create_indexable_fields_from_line(field_name: &str, line: &XYLine) -> Result<Vec<Fields>> {
    let num_points = line.num_points();
    let mut fields = Vec::with_capacity(num_points - 1);
    // create "flat" triangles
    let mut i = 0;
    let mut j = 1;
    while j < num_points {
      fields.push(
        Triangle::new(
          field_name,
          XYEncodingUtils::encode(line.get_x(i))?,
          XYEncodingUtils::encode(line.get_y(i))?,
          XYEncodingUtils::encode(line.get_x(j))?,
          XYEncodingUtils::encode(line.get_y(j))?,
          XYEncodingUtils::encode(line.get_x(i))?,
          XYEncodingUtils::encode(line.get_y(i))?,
        )?
        .into(),
      );
      i += 1;
      j += 1;
    }
    Ok(fields)
  }

  /// Creates indexable fields for point geometry.
  pub fn create_indexable_fields(field_name: &str, x: f32, y: f32) -> Result<Vec<Fields>> {
    Ok(vec![
      Triangle::new(
        field_name,
        XYEncodingUtils::encode(x)?,
        XYEncodingUtils::encode(y)?,
        XYEncodingUtils::encode(x)?,
        XYEncodingUtils::encode(y)?,
        XYEncodingUtils::encode(x)?,
        XYEncodingUtils::encode(y)?,
      )?
      .into(),
    ])
  }

  /// Matches indexed Cartesian shapes against a bounding box.
  pub fn new_box_query(
    field: &str,
    query_relation: QueryRelation,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
  ) -> Result<Query> {
    let rectangle = XYRectangle::new(min_x, max_x, min_y, max_y)?;
    Self::new_geometry_query(field, query_relation, [rectangle])
  }

  /// Matches indexed shapes against one or more lines.
  pub fn new_line_query<I>(field: &str, query_relation: QueryRelation, lines: I) -> Result<Query>
  where
    I: IntoIterator<Item = XYLine>,
  {
    Self::new_geometry_query(field, query_relation, lines)
  }

  /// Matches indexed Cartesian shapes against a polygon or an array of polygons.
  pub fn new_polygon_query<I>(
    field: &str,
    query_relation: QueryRelation,
    polygons: I,
  ) -> Result<Query>
  where
    I: IntoIterator<Item = XYPolygon>,
  {
    Self::new_geometry_query(field, query_relation, polygons)
  }

  /// Matches indexed shapes that satisfy the given [`QueryRelation`] with the supplied
  /// `[x, y]` points.
  pub fn new_point_query(
    field: &str,
    query_relation: QueryRelation,
    points: &[[f32; 2]],
  ) -> Result<Query> {
    let mut point_array = Vec::with_capacity(points.len());
    for point in points {
      point_array.push(XYPoint::new(point[0], point[1])?);
    }
    Self::new_geometry_query(field, query_relation, point_array)
  }

  /// Matches indexed Cartesian shapes against a circle or an array of circles.
  pub fn new_distance_query<I>(
    field: &str,
    query_relation: QueryRelation,
    circle: I,
  ) -> Result<Query>
  where
    I: IntoIterator<Item = XYCircle>,
  {
    Self::new_geometry_query(field, query_relation, circle)
  }

  /// Matches indexed shapes against one or more geometries using the specified [`QueryRelation`].
  /// Components do not support dateline crossing.
  pub fn new_geometry_query<T, I>(
    field: &str,
    query_relation: QueryRelation,
    xy_geometries: I,
  ) -> Result<Query>
  where
    T: XYGeometry + Into<XYGeometryEnum>,
    I: IntoIterator<Item = T>,
  {
    let xy_geometries: Vec<XYGeometryEnum> = xy_geometries.into_iter().map(Into::into).collect();
    if query_relation == QueryRelation::Contains && xy_geometries.len() > 1 {
      let mut builder = Builder::new();
      for geometry in xy_geometries {
        builder.add(
          Self::new_geometry_query(field, query_relation, [geometry])?,
          Occur::Must,
        )?;
      }
      return Ok(ConstantScoreQuery::new(builder.build()).into());
    }
    Ok(XYShapeQuery::new(field.to_string(), query_relation, xy_geometries)?.into())
  }
}
