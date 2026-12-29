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
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::polygon::Polygon;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::spatial3d::geom::geo_bbox::GeoBBoxEnum;
use crate::spatial3d::geom::geo_bbox_factory::GeoBBoxFactory;
use crate::spatial3d::geom::geo_circle::GeoCircleEnum;
use crate::spatial3d::geom::geo_circle_factory::GeoCircleFactory;
use crate::spatial3d::geom::geo_complex_polygon::GeoComplexPolygon;
use crate::spatial3d::geom::geo_composite_polygon::GeoCompositePolygon;
use crate::spatial3d::geom::geo_path::GeoPathEnum;
use crate::spatial3d::geom::geo_path_factory::GeoPathFactory;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::geo_polygon_factory::{GeoPolygonFactory, PolygonDescription};
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::planet_object::PlanetObject;
use crate::spatial3d::geom::standard_objects::GeoPolygonEnum;
use std::f64::consts::PI;
use std::sync::Arc;

/// Conversion routines shared by indexed points and doc values.
pub(crate) struct Geo3DUtil;

impl Geo3DUtil {
  /// The number of radians in one degree.
  pub(crate) const RADIANS_PER_DEGREE: f64 = PI / 180.0;

  /// Returns the smallest coordinate that encodes to `x`.
  pub(crate) fn decode_value_floor(x: i32, planet_model: &PlanetModel) -> f64 {
    debug_assert!(x <= planet_model.max_encoded_value && x >= planet_model.min_encoded_value);
    if x == planet_model.min_encoded_value {
      return -planet_model.max_value;
    }
    f64::from(x) * planet_model.decode
  }

  /// Returns the largest coordinate that encodes to `x`.
  pub(crate) fn decode_value_ceil(x: i32, planet_model: &PlanetModel) -> f64 {
    debug_assert!(x <= planet_model.max_encoded_value && x >= planet_model.min_encoded_value);
    if x == planet_model.max_encoded_value {
      return planet_model.max_value;
    }
    (f64::from(x.wrapping_add(1)) * planet_model.decode).next_down()
  }

  /// Converts degrees to radians.
  pub(crate) fn from_degrees(degrees: f64) -> f64 {
    degrees * Self::RADIANS_PER_DEGREE
  }

  /// Converts one or more polygons. Skip degenerate components and return an
  /// empty composite if the only polygon is degenerate.
  pub(crate) fn from_polygon(
    planet_model: Arc<PlanetModel>,
    polygons: &[Polygon],
  ) -> Result<GeoPolygonEnum> {
    if polygons.is_empty() {
      return Err(LuceneError::illegal_argument("need at least one polygon"));
    }
    let shape = if polygons.len() == 1 {
      let component = Self::from_single_polygon(&planet_model, &polygons[0])?;
      match component {
        // A degenerate polygon becomes an empty composite.
        None => GeoCompositePolygon::new(planet_model).into(),
        Some(component) => component,
      }
    } else {
      let mut poly = GeoCompositePolygon::new(planet_model);
      for p in polygons {
        let component = Self::from_single_polygon(poly.get_planet_model(), p)?;
        if let Some(component) = component {
          poly.add_shape(component)?;
        }
      }
      poly.into()
    };
    Ok(shape)
  }

  /// Builds a complex polygon from the outer rings and their nested holes.
  pub(crate) fn from_large_polygon(
    planet_model: Arc<PlanetModel>,
    polygons: &[Polygon],
  ) -> Result<GeoComplexPolygon> {
    if polygons.is_empty() {
      return Err(LuceneError::illegal_argument("need at least one polygon"));
    }
    let descriptions = Self::convert_to_description(&planet_model, polygons)?;
    GeoPolygonFactory::make_large_geo_polygon(planet_model, &descriptions)
  }

  /// Converts paired coordinates in degrees and a path width in meters to a path.
  /// Check each latitude before its longitude.
  pub(crate) fn from_path(
    planet_model: Arc<PlanetModel>,
    path_latitudes: &[f64],
    path_longitudes: &[f64],
    path_width_meters: f64,
  ) -> Result<GeoPathEnum> {
    if path_latitudes.len() != path_longitudes.len() {
      return Err(LuceneError::illegal_argument(
        "same number of latitudes and longitudes required",
      ));
    }
    let mut points = Vec::with_capacity(path_latitudes.len());
    for (&latitude, &longitude) in path_latitudes.iter().zip(path_longitudes) {
      GeoUtils::check_latitude(latitude)?;
      GeoUtils::check_longitude(longitude)?;
      points.push(GeoPoint::new(
        &planet_model,
        Self::from_degrees(latitude),
        Self::from_degrees(longitude),
      )?);
    }
    let radius_radians =
      path_width_meters / (planet_model.get_mean_radius() * planet_model.xy_scaling);
    GeoPathFactory::make_geo_path(planet_model, radius_radians, points)
  }

  /// Creates a circle from a center in degrees and a radius in meters.
  /// The radius should be finite and non-negative.
  pub(crate) fn from_distance(
    planet_model: Arc<PlanetModel>,
    latitude: f64,
    longitude: f64,
    radius_meters: f64,
  ) -> Result<GeoCircleEnum> {
    GeoUtils::check_latitude(latitude)?;
    GeoUtils::check_longitude(longitude)?;
    let radius_radians = radius_meters / planet_model.get_mean_radius();
    GeoCircleFactory::make_geo_circle(
      planet_model,
      Self::from_degrees(latitude),
      Self::from_degrees(longitude),
      radius_radians,
    )
  }

  /// Creates a box from minimum and maximum latitudes and longitudes in degrees.
  pub(crate) fn from_box(
    planet_model: Arc<PlanetModel>,
    min_latitude: f64,
    max_latitude: f64,
    min_longitude: f64,
    max_longitude: f64,
  ) -> Result<GeoBBoxEnum> {
    GeoUtils::check_latitude(min_latitude)?;
    GeoUtils::check_longitude(min_longitude)?;
    GeoUtils::check_latitude(max_latitude)?;
    GeoUtils::check_longitude(max_longitude)?;
    GeoBBoxFactory::make_geo_bbox(
      planet_model,
      Self::from_degrees(max_latitude),
      Self::from_degrees(min_latitude),
      Self::from_degrees(min_longitude),
      Self::from_degrees(max_longitude),
    )
  }

  /// Builds a polygon after converting its holes. Degenerate rings yield `None`.
  fn from_single_polygon(
    planet_model: &Arc<PlanetModel>,
    polygon: &Polygon,
  ) -> Result<Option<GeoPolygonEnum>> {
    // Assemble holes first. Geo3D uses the same polygon sense on inner
    // and outer rings, so process the holes recursively.
    let the_holes = polygon.get_holes();
    let mut hole_list = Vec::with_capacity(the_holes.len());
    for hole in the_holes {
      let component = Self::from_single_polygon(planet_model, hole)?;
      if let Some(component) = component {
        hole_list.push(component);
      }
    }

    // Now convert the polygon itself.
    let poly_lats = polygon.get_poly_lats();
    let poly_lons = polygon.get_poly_lons();
    // Polygon has already checked the coordinates. It repeats the first point
    // at the end, while Geo3D closes the ring implicitly. Skip that last point
    // and visit the remaining vertices in reverse order.
    let mut points = Vec::with_capacity(poly_lats.len() - 1);
    for i in 0..poly_lats.len() - 1 {
      let index = poly_lats.len() - 2 - i;
      points.push(GeoPoint::new(
        planet_model,
        Self::from_degrees(poly_lats[index]),
        Self::from_degrees(poly_lons[index]),
      )?);
    }
    // An empty list and no holes describe the same ring. Only share nonempty holes across tiles.
    let holes = (!hole_list.is_empty()).then_some(hole_list);
    GeoPolygonFactory::make_geo_polygon_with_holes(Arc::clone(planet_model), points, holes)
  }

  /// Converts each ring and its holes to a description for the large polygon factory.
  fn convert_to_description(
    planet_model: &PlanetModel,
    polygons: &[Polygon],
  ) -> Result<Vec<PolygonDescription>> {
    let mut descriptions = Vec::with_capacity(polygons.len());
    for polygon in polygons {
      let the_holes = polygon.get_holes();
      let holes = Self::convert_to_description(planet_model, the_holes)?;
      // Now convert the polygon itself. Polygon has already checked the coordinates.
      let poly_lats = polygon.get_poly_lats();
      let poly_lons = polygon.get_poly_lons();
      let mut points = Vec::with_capacity(poly_lats.len() - 1);
      // Skip the repeated closing vertex and reverse the ring as in from_single_polygon.
      for i in 0..poly_lats.len() - 1 {
        let index = poly_lats.len() - 2 - i;
        points.push(GeoPoint::new(
          planet_model,
          Self::from_degrees(poly_lats[index]),
          Self::from_degrees(poly_lons[index]),
        )?);
      }
      descriptions.push(PolygonDescription::with_holes(points, holes));
    }
    Ok(descriptions)
  }
}
