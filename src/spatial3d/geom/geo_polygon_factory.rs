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
use super::geo_complex_polygon::GeoComplexPolygon;
use super::geo_composite_polygon::GeoCompositePolygon;
use super::geo_concave_polygon::GeoConcavePolygon;
use super::geo_convex_polygon::GeoConvexPolygon;
use super::geo_point::GeoPoint;
use super::membership::Membership;
use super::plane::Plane;
use super::planet_model::PlanetModel;
use super::sided_plane::SidedPlane;
use super::standard_objects::GeoPolygonEnum;
use super::vector::Vector;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::java_random::JavaRandom;
use crate::core::util::number::java_sin_cos;
use std::collections::HashSet;
use std::f64::consts::PI;
use std::ptr;
use std::sync::Arc;

/// Constructs polygons by tiling a ring or by indexing the edges of large rings.
///
/// Vertex order determines which side of a ring is filled. Viewed from a test pole,
/// a clockwise ring includes the pole and a counterclockwise ring excludes it.
/// Reversing the ring therefore selects the complementary region.
pub struct GeoPolygonFactory;
const SMALL_POLYGON_CUTOFF_EDGES: usize = 100;
// A ring may produce many tiles. They all use the same hole polygons.
type Holes = Option<Arc<[GeoPolygonEnum]>>;

impl GeoPolygonFactory {
  /// Constructs a known concave polygon whose maximum extent exceeds π.
  /// Each edge uses an adjacent vertex to identify its exterior side.
  /// If the ring's sidedness is unknown, use [`Self::make_geo_polygon`].
  pub fn make_geo_concave_polygon(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
  ) -> Result<GeoConcavePolygon> {
    GeoConcavePolygon::new(planet_model, point_list)
  }

  /// Constructs a known convex polygon whose maximum extent is at most π.
  /// Each edge uses an adjacent vertex to identify its interior side.
  /// If the ring's sidedness is unknown, use [`Self::make_geo_polygon`].
  pub fn make_geo_convex_polygon(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
  ) -> Result<GeoConvexPolygon> {
    GeoConvexPolygon::new(planet_model, point_list)
  }

  /// Constructs a known concave ring as in [`Self::make_geo_concave_polygon`].
  /// Each hole includes the region outside its boundary. Pass `None` for no holes.
  pub fn make_geo_concave_polygon_with_holes(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
    holes: Option<Vec<GeoPolygonEnum>>,
  ) -> Result<GeoConcavePolygon> {
    GeoConcavePolygon::with_holes(planet_model, point_list, holes)
  }

  /// Constructs a known convex ring as in [`Self::make_geo_convex_polygon`].
  /// Each hole includes the region outside its boundary. Pass `None` for no holes.
  pub fn make_geo_convex_polygon_with_holes(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
    holes: Option<Vec<GeoPolygonEnum>>,
  ) -> Result<GeoConvexPolygon> {
    GeoConvexPolygon::with_holes(planet_model, point_list, holes)
  }
}

/// A polygon ring and its nested holes.
#[derive(Clone, Debug)]
pub struct PolygonDescription {
  /// Vertices of the outer boundary.
  pub points: Vec<GeoPoint>,
  /// Each nested ring reverses which side is considered inside.
  pub holes: Vec<PolygonDescription>,
}
impl PolygonDescription {
  /// Describes a single ring without holes.
  pub fn new(points: Vec<GeoPoint>) -> Self {
    Self::with_holes(points, Vec::new())
  }
  /// Describes an outer ring and the rings nested inside it.
  pub fn with_holes(points: Vec<GeoPoint>, holes: Vec<PolygonDescription>) -> Self {
    Self { points, holes }
  }
}

impl GeoPolygonFactory {
  /// Builds the described ring and its nested holes, using zero leniency.
  pub fn make_geo_polygon_from_description(
    planet_model: Arc<PlanetModel>,
    description: &PolygonDescription,
  ) -> Result<Option<GeoPolygonEnum>> {
    Self::make_geo_polygon_from_description_with_leniency(planet_model, description, 0.0)
  }

  /// Processes holes first. Small rings are tiled when possible. Large rings and
  /// rings that cannot be tiled are indexed together with their holes.
  /// Returns `None` when filtering eliminates the ring or one of its holes.
  ///
  /// The edge filter uses the plane's numerical tolerance. The supplied
  /// `leniency_value` is passed through to the filter but does not change that test.
  pub fn make_geo_polygon_from_description_with_leniency(
    planet_model: Arc<PlanetModel>,
    description: &PolygonDescription,
    leniency_value: f64,
  ) -> Result<Option<GeoPolygonEnum>> {
    // Build the holes recursively before selecting a representation for the outer ring.
    // Keep the descriptions for the fallback, which needs the original vertices.
    let holes = if !description.holes.is_empty() {
      let mut holes = Vec::with_capacity(description.holes.len());
      for hole_description in &description.holes {
        let Some(gp) = Self::make_geo_polygon_from_description_with_leniency(
          planet_model.clone(),
          hole_description,
          leniency_value,
        )?
        else {
          return Ok(None);
        };
        holes.push(gp);
      }
      Some(Arc::from(holes))
    } else {
      None
    };
    // Use the input vertex count, before removing duplicates, to choose the tiling path.
    if description.points.len() <= SMALL_POLYGON_CUTOFF_EDGES {
      let Some(first_filtered_point_list) = Self::filter_points(&description.points)? else {
        return Ok(None);
      };
      let Some(filtered_point_list) =
        Self::filter_edges(&first_filtered_point_list, leniency_value)?
      else {
        return Ok(None);
      };
      // Small rings use the center of mass first. A test pole on an edge is ambiguous.
      let attempt = (|| -> TileResult<GeoCompositePolygon> {
        let center_of_mass = Self::get_center_of_mass(&planet_model, &filtered_point_list);
        if let Some(inside) = Self::is_inside_polygon(&center_of_mass, &filtered_point_list) {
          return Self::generate_geo_polygon(
            &planet_model,
            &filtered_point_list,
            &holes,
            &center_of_mass,
            inside,
          );
        }
        // An inconclusive winding needs a different pole. Use a repeatable sequence
        // so that the same input visits the same candidate points.
        let mut generator = JavaRandom::new(1234);
        for _ in 0..1_000_000 {
          let pole = Self::pick_pole(&mut generator, &planet_model, &filtered_point_list);
          if let Some(inside) = Self::is_inside_polygon(&pole, &filtered_point_list) {
            return Self::generate_geo_polygon(
              &planet_model,
              &filtered_point_list,
              &holes,
              &pole,
              inside,
            );
          }
        }
        Err(
          LuceneError::illegal_argument(format!(
            "cannot find a point that is inside the polygon {}",
            point_list_string(&filtered_point_list)
          ))
          .into(),
        )
      })();
      match attempt {
        Ok(polygon) => return Ok(Some(polygon.into())),
        Err(TileError::Failure(error)) => return Err(error),
        Err(TileError::TileException(_)) => {},
      }
    }
    // Large rings and recoverable tiling failures use one index for all the rings,
    // including the original hole boundaries.
    let polygon = Self::make_large_geo_polygon(planet_model, std::slice::from_ref(description))?;
    Ok(Some(polygon.into()))
  }

  /// Tiles the ring defined by these vertices. The closing edge is implicit.
  /// Returns `None` when too few distinct, non-coplanar points survive.
  pub fn make_geo_polygon(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
  ) -> Result<Option<GeoPolygonEnum>> {
    Self::make_geo_polygon_with_holes(planet_model, point_list, None)
  }

  /// Tiles a ring with existing hole polygons. Holes must be oriented to
  /// accept points outside the region they exclude.
  pub fn make_geo_polygon_with_holes(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
    holes: Option<Vec<GeoPolygonEnum>>,
  ) -> Result<Option<GeoPolygonEnum>> {
    Self::make_geo_polygon_with_leniency(planet_model, point_list, holes, 0.0)
  }

  /// Attempts tiling after filtering duplicate points and coplanar edges.
  /// If tiling fails, a ring with no prebuilt holes can use the large polygon algorithm.
  /// The filter accepts `leniency_value` for compatibility and applies the fixed
  /// coplanarity tolerance of the plane.
  pub fn make_geo_polygon_with_leniency(
    planet_model: Arc<PlanetModel>,
    point_list: Vec<GeoPoint>,
    holes: Option<Vec<GeoPolygonEnum>>,
    leniency_value: f64,
  ) -> Result<Option<GeoPolygonEnum>> {
    let holes: Holes = holes.map(Arc::from);
    let Some(first_filtered_point_list) = Self::filter_points(&point_list)? else {
      return Ok(None);
    };
    let Some(filtered_point_list) = Self::filter_edges(&first_filtered_point_list, leniency_value)?
    else {
      return Ok(None);
    };
    let attempt = (|| -> TileResult<GeoCompositePolygon> {
      // The projected vertex sum is cheap to try. Only sample other poles if it
      // does not give a definite winding direction.
      let center_of_mass = Self::get_center_of_mass(&planet_model, &filtered_point_list);
      if let Some(inside) = Self::is_inside_polygon(&center_of_mass, &filtered_point_list) {
        return Self::generate_geo_polygon(
          &planet_model,
          &filtered_point_list,
          &holes,
          &center_of_mass,
          inside,
        );
      }
      let mut generator = JavaRandom::new(1234);
      for _ in 0..1_000_000 {
        let pole = Self::pick_pole(&mut generator, &planet_model, &filtered_point_list);
        if let Some(inside) = Self::is_inside_polygon(&pole, &filtered_point_list) {
          return Self::generate_geo_polygon(
            &planet_model,
            &filtered_point_list,
            &holes,
            &pole,
            inside,
          );
        }
      }
      Err(
        LuceneError::illegal_argument(format!(
          "cannot find a point that is inside the polygon {}",
          point_list_string(&filtered_point_list)
        ))
        .into(),
      )
    })();
    match attempt {
      Ok(polygon) => Ok(Some(polygon.into())),
      Err(TileError::Failure(error)) => Err(error),
      Err(TileError::TileException(message)) => {
        // The fallback needs the vertices of every ring. A prebuilt hole cannot
        // be converted back into its original ring description here.
        if holes.as_ref().is_some_and(|holes| !holes.is_empty()) {
          return Err(LuceneError::illegal_argument(message));
        }
        let polygon =
          Self::make_large_geo_polygon(planet_model, &[PolygonDescription::new(point_list)])?;
        Ok(Some(polygon.into()))
      },
    }
  }

  /// Projects the sum of all vertex vectors onto the planet's surface.
  fn get_center_of_mass(planet_model: &PlanetModel, points: &[GeoPoint]) -> GeoPoint {
    let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
    for point in points {
      x += point.x;
      y += point.y;
      z += point.z;
    }
    // Projection onto the surface also normalizes the sum, so its scale is immaterial.
    planet_model.create_surface_point_xyz(x, y, z)
  }

  /// Constructs a complex polygon from rings with many edges.
  ///
  /// This factory does little validation. Rings may be disjoint or nested, but
  /// their edges must not intersect. Describe each nested ring as a child of
  /// its enclosing ring. Holes may be nested to any depth.
  ///
  /// Clockwise rings include their interior. Counterclockwise rings exclude it.
  pub fn make_large_geo_polygon(
    planet_model: Arc<PlanetModel>,
    shapes_list: &[PolygonDescription],
  ) -> Result<GeoComplexPolygon> {
    // Flatten the nesting into edge rings. One pole with known membership is
    // enough to classify points by the parity of crossings of all these boundaries.
    let mut points_list = Vec::new();
    let mut test_point_shape = None;
    for shape in shapes_list {
      test_point_shape = Self::convert_polygon(&mut points_list, shape, test_point_shape, true)?;
    }
    let test_point_shape = test_point_shape.ok_or_else(|| {
      LuceneError::illegal_argument(
        "couldn't find a non-degenerate polygon for in-set determination",
      )
    })?;
    // A successful attempt moves the rings into the polygon's index.
    let center_of_mass =
      Self::get_center_of_mass(&planet_model, &points_list[test_point_shape.points]);
    if let Some(polygon) = test_point_shape.create_geo_complex_polygon(
      &planet_model,
      &mut points_list,
      center_of_mass,
    )? {
      return Ok(polygon);
    }
    // The projected center was inconclusive. Repeatably sample near vertices
    // of the selected leaf ring until the crossing test can use the pole.
    let mut generator = JavaRandom::new(1234);
    for _ in 0..1_000_000 {
      let pole = Self::pick_pole(
        &mut generator,
        &planet_model,
        &points_list[test_point_shape.points],
      );
      if let Some(polygon) =
        test_point_shape.create_geo_complex_polygon(&planet_model, &mut points_list, pole)?
      {
        return Ok(polygon);
      }
    }
    Err(LuceneError::illegal_argument(format!(
      "cannot find a point that is inside the polygon {}",
      point_list_string(&points_list[test_point_shape.points])
    )))
  }

  /// Appends filtered rings in depth-first order, reversing inside and outside
  /// for every hole. Keep the smallest ring with no holes for the pole test.
  fn convert_polygon(
    points_list: &mut Vec<Vec<GeoPoint>>,
    shape: &PolygonDescription,
    mut test_point_shape: Option<BestShape>,
    must_be_inside: bool,
  ) -> Result<Option<BestShape>> {
    // Ignore a degenerate ring together with its descendants.
    let Some(filtered_points) = Self::filter_points(&shape.points)? else {
      return Ok(test_point_shape);
    };
    // A leaf has no enclosed holes to change membership. Prefer the fewest
    // vertices so that testing each candidate pole takes less work.
    if shape.holes.is_empty()
      && test_point_shape
        .as_ref()
        .is_none_or(|best| points_list[best.points].len() > filtered_points.len())
    {
      test_point_shape = Some(BestShape {
        points: points_list.len(),
        pole_must_be_inside: must_be_inside,
      });
    }
    points_list.push(filtered_points);
    for hole in &shape.holes {
      test_point_shape =
        Self::convert_polygon(points_list, hole, test_point_shape, !must_be_inside)?;
    }
    Ok(test_point_shape)
  }
}

/// A ring without holes, chosen to determine in-set membership for a large polygon.
struct BestShape {
  // The ring index stays valid while the factory tries candidate poles.
  points: usize,
  pole_must_be_inside: bool,
}
impl BestShape {
  /// Uses the test point or its antipode according to the nesting depth.
  /// An ambiguous winding or a failed crossing test requires another pole.
  fn create_geo_complex_polygon(
    &self,
    planet_model: &Arc<PlanetModel>,
    points_list: &mut Vec<Vec<GeoPoint>>,
    test_point: GeoPoint,
  ) -> Result<Option<GeoComplexPolygon>> {
    if let Some(is_test_point_inside) =
      GeoPolygonFactory::is_inside_polygon(&test_point, &points_list[self.points])
    {
      let polygon = if is_test_point_inside == self.pole_must_be_inside {
        GeoComplexPolygon::from_points_list(
          planet_model.clone(),
          points_list,
          test_point,
          is_test_point_inside,
        )
      } else {
        // The winding selects the other side. The antipode reverses the winding
        // and must also reverse the recorded membership.
        GeoComplexPolygon::from_points_list(
          planet_model.clone(),
          points_list,
          GeoPoint::from_xyz(-test_point.x, -test_point.y, -test_point.z),
          !is_test_point_inside,
        )
      };
      return match polygon {
        Ok(polygon) => Ok(Some(polygon)),
        // A geometrically unusable pole can be retried. Propagate other errors.
        Err(e) if matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)) => Ok(None),
        Err(e) => Err(e),
      };
    }
    Ok(None)
  }
}

impl GeoPolygonFactory {
  /// Orients the first edge toward the test point. If a tile contains the
  /// point, rebuild without early termination. Reverse the plane whenever
  /// the provisional membership disagrees with the expected winding.
  fn generate_geo_polygon(
    planet_model: &Arc<PlanetModel>,
    filtered_point_list: &[GeoPoint],
    holes: &Holes,
    test_point: &GeoPoint,
    test_point_inside: bool,
  ) -> TileResult<GeoCompositePolygon> {
    let initial_plane =
      SidedPlane::new(test_point, &filtered_point_list[0], &filtered_point_list[1])?;
    let mut rval = GeoCompositePolygon::new(planet_model.clone());
    let mut seen_concave = false;
    if !Self::build_polygon_shape(
      &mut rval,
      &mut seen_concave,
      planet_model,
      filtered_point_list,
      &[],
      0,
      1,
      initial_plane,
      holes,
      Some(test_point),
    )? {
      // The test point was inside one of the pieces. Build again without the early exit.
      if test_point_inside {
        rval = GeoCompositePolygon::new(planet_model.clone());
        seen_concave = false;
        Self::build_polygon_shape(
          &mut rval,
          &mut seen_concave,
          planet_model,
          filtered_point_list,
          &[],
          0,
          1,
          initial_plane,
          holes,
          None,
        )?;
        return Ok(rval);
      }
      rval = GeoCompositePolygon::new(planet_model.clone());
      seen_concave = false;
      Self::build_polygon_shape(
        &mut rval,
        &mut seen_concave,
        planet_model,
        filtered_point_list,
        &[],
        0,
        1,
        SidedPlane::reversed(&initial_plane),
        holes,
        None,
      )?;
      return Ok(rval);
    }
    // The tentative tiling ran to completion without containing the pole.
    // Keep it for an outside pole, otherwise rebuild with the opposite siding.
    if !test_point_inside {
      return Ok(rval);
    }
    rval = GeoCompositePolygon::new(planet_model.clone());
    seen_concave = false;
    Self::build_polygon_shape(
      &mut rval,
      &mut seen_concave,
      planet_model,
      filtered_point_list,
      &[],
      0,
      1,
      SidedPlane::reversed(&initial_plane),
      holes,
      None,
    )?;
    Ok(rval)
  }

  /// Removes adjacent numerically identical points, including across the closing edge.
  pub(crate) fn filter_points(input: &[GeoPoint]) -> Result<Option<Vec<GeoPoint>>> {
    let mut no_identical_points = Vec::with_capacity(input.len());
    // Find the first point of the run that spans the closing edge.
    let mut start_index = None;
    let compare_point = input.first().ok_or_else(|| {
      LuceneError::array_index_out_of_bounds("Index 0 out of bounds for length 0")
    })?;
    for i in 0..input.len() - 1 {
      let the_point = &input[Self::get_legal_index(-(i as isize) - 1, input.len())];
      if !the_point.is_numerically_identical(compare_point) {
        start_index = Some(Self::get_legal_index(-(i as isize), input.len()));
        break;
      }
    }
    let Some(start_index) = start_index else {
      return Ok(None);
    };
    // Keep the first vertex of each run and compare the rest to that vertex.
    // Stop on returning to the starting index, including across the closing edge.
    let mut current_index = start_index;
    loop {
      let current_point = &input[current_index];
      no_identical_points.push(current_point.clone());
      loop {
        current_index = Self::get_legal_index(current_index as isize + 1, input.len());
        if current_index == start_index {
          break;
        }
        let next_non_identical_point = &input[current_index];
        if !next_non_identical_point.is_numerically_identical(current_point) {
          break;
        }
      }
      if current_index == start_index {
        break;
      }
    }
    if no_identical_points.len() < 3 {
      return Ok(None);
    }
    Ok(Some(no_identical_points))
  }

  /// Tries each starting edge in turn until a sequence of non-coplanar edges
  /// closes safely. A single surviving point cannot form a ring.
  pub(crate) fn filter_edges(
    no_identical_points: &[GeoPoint],
    leniency_value: f64,
  ) -> Result<Option<Vec<GeoPoint>>> {
    // Removing a coplanar point changes the next triple tested. A different
    // starting edge can therefore produce a path that closes safely.
    for i in 0..no_identical_points.len() {
      if let Some(result_path) = Self::find_safe_path(no_identical_points, i, leniency_value)?
        && result_path.points.len() > 1
      {
        let mut rval = Vec::with_capacity(no_identical_points.len());
        result_path.fill_in_list(&mut rval);
        return Ok(Some(rval));
      }
    }
    Ok(None)
  }

  /// Follows the ring from one starting edge, coalescing coplanar runs.
  /// The coplanarity test uses the plane's own numerical tolerance.
  fn find_safe_path(
    points: &[GeoPoint],
    start_index: usize,
    _leniency_value: f64,
  ) -> Result<Option<SafePath<'_>>> {
    let mut safe_path = SafePath { points: Vec::new() };
    let mut i = start_index;
    while i < start_index + points.len() {
      // Keep the start fixed while extending this edge to the farthest usable
      // endpoint. This tests coplanarity over the longer span.
      let start_point_index = Self::get_legal_index(i as isize - 1, points.len());
      let start_point = &points[start_point_index];
      let mut end_point_index = Self::get_legal_index(i as isize, points.len());
      let mut end_point = &points[end_point_index];
      if start_point.is_numerically_identical(end_point) {
        i += 1;
        continue;
      }
      // Skip coplanar edges. If we reach the starting edge, this path cannot close safely.
      loop {
        let next_point_index = Self::get_legal_index(end_point_index as isize + 1, points.len());
        let next_point = &points[next_point_index];
        // The run doubles back to its start, so this choice of starting edge fails.
        if start_point.is_numerically_identical(next_point) {
          return Ok(None);
        }
        if !Plane::are_points_coplanar(start_point, end_point, next_point)? {
          break;
        }
        if end_point_index == start_index {
          return Ok(None);
        }
        end_point_index = next_point_index;
        end_point = next_point;
        i += 1;
      }
      // Returning to the first endpoint closes the path without appending it twice.
      if !safe_path.points.is_empty() && end_point_index == start_index {
        break;
      }
      // Validate the final pair as a plane before recording the endpoint.
      let _current_plane = Plane::from_points(start_point, end_point)?;
      safe_path.points.push(end_point);
      i += 1;
    }
    Ok((!safe_path.points.is_empty()).then_some(safe_path))
  }

  /// Chooses a nearby point by rotating a random offset around a vertex.
  /// The first three points determine the maximum angular offset.
  fn pick_pole(
    generator: &mut JavaRandom,
    planet_model: &PlanetModel,
    points: &[GeoPoint],
  ) -> GeoPoint {
    let point_index = generator.next_int(points.len() as i32) as usize;
    let close_point = &points[point_index];
    let angle = generator.next_double() * PI * 2.0 - PI;
    // Use the larger of the first two arcs from vertex zero as the sampling
    // radius, independently of which vertex was picked as the center.
    let mut max_arc_distance = points[0].arc_distance(&points[1]);
    let trial_arc_distance = points[0].arc_distance(&points[2]);
    if trial_arc_distance > max_arc_distance {
      max_arc_distance = trial_arc_distance;
    }
    let arc_distance = max_arc_distance - generator.next_double() * max_arc_distance;
    // Rotate a point near the X axis to lie near the selected vertex.
    let (sin_arc_distance, x) = java_sin_cos(arc_distance);
    let (sin_angle, cos_angle) = java_sin_cos(angle);
    let y = cos_angle * sin_arc_distance;
    let z = sin_angle * sin_arc_distance;
    let (sin_latitude, cos_latitude) = java_sin_cos(close_point.get_latitude());
    let (sin_longitude, cos_longitude) = java_sin_cos(close_point.get_longitude());
    // Rotate (1, 0, 0) to the vertex direction, first in XZ by latitude and
    // then in XY by longitude. Apply the same rotations to the sampled offset.
    let x1 = x * cos_latitude - z * sin_latitude;
    let y1 = y;
    let z1 = x * sin_latitude + z * cos_latitude;
    let x2 = x1 * cos_longitude - y1 * sin_longitude;
    let y2 = x1 * sin_longitude + y1 * cos_longitude;
    let z2 = z1;
    // Project the rotated direction back onto the ellipsoid.
    planet_model.create_surface_point_xyz(x2, y2, z2)
  }

  /// Determines winding about the test point. `None` means the pole is inconclusive.
  fn is_inside_polygon(point: &GeoPoint, poly_points: &[GeoPoint]) -> Option<bool> {
    let latitude = point.get_latitude();
    let longitude = point.get_longitude();
    let (sin_latitude, cos_latitude) = java_sin_cos(latitude);
    let (sin_longitude, cos_longitude) = java_sin_cos(longitude);
    // Sum the signed angle changes around the test pole. Crossings of the
    // angle discontinuity are normalized to a single turn.
    let mut arc_distance = 0.0;
    let mut prev_angle: Option<f64> = None;
    for poly_point in poly_points {
      let angle = Self::compute_angle(
        poly_point,
        sin_latitude,
        cos_latitude,
        sin_longitude,
        cos_longitude,
      )?;
      if let Some(prev) = prev_angle {
        // Use the shorter angular difference when the two angles straddle ±π.
        let mut angle_delta = angle - prev;
        if angle_delta < -PI {
          angle_delta += PI * 2.0;
        }
        if angle_delta > PI {
          angle_delta -= PI * 2.0;
        }
        // A half turn at the positive π boundary leaves the direction ambiguous.
        if (angle_delta - PI).abs() < Vector::MINIMUM_ANGULAR_RESOLUTION {
          return None;
        }
        arc_distance += angle_delta;
      }
      prev_angle = Some(angle);
    }
    // Include the closing edge in the winding.
    if let Some(prev) = prev_angle {
      let last_angle = Self::compute_angle(
        &poly_points[0],
        sin_latitude,
        cos_latitude,
        sin_longitude,
        cos_longitude,
      )?;
      let mut angle_delta = last_angle - prev;
      if angle_delta < -PI {
        angle_delta += PI * 2.0;
      }
      if angle_delta > PI {
        angle_delta -= PI * 2.0;
      }
      if (angle_delta - PI).abs() < Vector::MINIMUM_ANGULAR_RESOLUTION {
        return None;
      }
      arc_distance += angle_delta;
    }
    // With no net winding, this pole cannot distinguish the two orientations.
    if arc_distance.abs() < Vector::MINIMUM_ANGULAR_RESOLUTION {
      return None;
    }
    Some(arc_distance > 0.0)
  }

  /// Rotates the test pole onto the X axis and measures the angle in the YZ
  /// plane. A point on the axis has no defined angle.
  fn compute_angle(
    point: &GeoPoint,
    sin_latitude: f64,
    cos_latitude: f64,
    sin_longitude: f64,
    cos_longitude: f64,
  ) -> Option<f64> {
    // Undo longitude in XY and latitude in XZ. Only the final Y and Z are
    // needed to measure the angle around the pole.
    let x1 = point.x * cos_longitude + point.y * sin_longitude;
    let y1 = -point.x * sin_longitude + point.y * cos_longitude;
    let z1 = point.z;
    let y2 = y1;
    let z2 = -x1 * sin_latitude + z1 * cos_latitude;
    if (y2 * y2 + z2 * z2).sqrt() < Vector::MINIMUM_RESOLUTION {
      return None;
    }
    Some(libm::atan2(z2, y2))
  }

  /// Remove convex tiles from the ring, leaving at most one concave component.
  ///
  /// Returns `false` as soon as a tile contains the test point. The caller can then
  /// choose the correct side and rebuild. With no test point the whole ring is tiled.
  #[allow(clippy::too_many_arguments)]
  pub(crate) fn build_polygon_shape<P: AsRef<GeoPoint>>(
    rval: &mut GeoCompositePolygon,
    seen_concave: &mut bool,
    planet_model: &Arc<PlanetModel>,
    points_list: &[P],
    internal_edges: &[bool],
    start_point_index: usize,
    end_point_index: usize,
    starting_edge: SidedPlane,
    holes: &Holes,
    test_point: Option<&GeoPoint>,
  ) -> TileResult<bool> {
    let mut edge_buffer = EdgeBuffer::new(
      points_list,
      internal_edges,
      start_point_index,
      end_point_index,
      starting_edge,
    )?;
    // Try each edge until a complete pass removes no more convex pieces.
    let mut stopping_point = edge_buffer.pick_one();
    let mut current_edge = stopping_point;
    while let Some(current) = current_edge {
      let Some(found_it) = Self::find_convex_polygon(
        planet_model,
        current,
        rval,
        &mut edge_buffer,
        holes,
        test_point,
      )?
      else {
        return Ok(false);
      };
      if found_it {
        // Replacing a section changes its neighbors. Restart the full pass
        // from a live edge of the shortened ring.
        stopping_point = edge_buffer.pick_one();
        current_edge = stopping_point;
        continue;
      }
      current_edge = Some(edge_buffer.get_next(current));
      if current_edge == stopping_point {
        break;
      }
    }

    // Check that the remaining polygon really is concave. A bad edge may need a
    // triangle taken out of the middle, leaving two rings to process separately.
    let mut found_bad_edge = false;
    for check_id in edge_buffer.iter() {
      let check_edge = edge_buffer.edges[check_id];
      // A concave remainder has a convex complement. Every other vertex must
      // therefore lie on the accepted side of each reversed edge plane.
      let flipped_plane = SidedPlane::reversed(&check_edge.plane);
      for confirm_id in edge_buffer.iter() {
        if confirm_id == check_id {
          continue;
        }
        let confirm_edge = edge_buffer.edges[confirm_id];
        let the_point = if !ptr::eq(check_edge.start_point, confirm_edge.start_point)
          && !ptr::eq(check_edge.end_point, confirm_edge.start_point)
          && !flipped_plane.is_within_vector(confirm_edge.start_point)?
        {
          confirm_edge.start_point
        } else if !ptr::eq(check_edge.start_point, confirm_edge.end_point)
          && !ptr::eq(check_edge.end_point, confirm_edge.end_point)
          && !flipped_plane.is_within_vector(confirm_edge.end_point)?
        {
          confirm_edge.end_point
        } else {
          continue;
        };
        found_bad_edge = true;
        // A coplanar third vertex would give a degenerate triangle. Keep looking
        // for another way to split the ring before rejecting the tiling.
        if Plane::are_points_coplanar(check_edge.start_point, check_edge.end_point, the_point)? {
          continue;
        }
        let third_part_points = vec![
          check_edge.start_point.clone(),
          check_edge.end_point.clone(),
          the_point.clone(),
        ];
        // Preserve the original edge flag. The two diagonals shared with the
        // recursive rings are internal and must not count as boundary crossings.
        let third_part_internal = vec![check_edge.is_internal, true];
        debug_assert!(check_edge.plane.is_within_vector(the_point)?);
        let convex_part = GeoConvexPolygon::with_shared_holes_and_internal_edges(
          planet_model.clone(),
          third_part_points,
          holes.clone(),
          third_part_internal,
          true,
        )?;
        rval.add_shape(convex_part)?;

        // Follow predecessors back to the third vertex of the new triangle.
        // Both recursive rings borrow the original vertices so that adjacent
        // edges still meet at the same point by identity.
        let mut loop_id = edge_buffer.get_previous(check_id);
        let mut first_part_points = Vec::new();
        let mut first_part_internal = Vec::new();
        loop {
          let loop_edge = &edge_buffer.edges[loop_id];
          first_part_points.push(loop_edge.end_point);
          if ptr::eq(loop_edge.end_point, the_point) {
            break;
          }
          first_part_internal.push(loop_edge.is_internal);
          loop_id = edge_buffer.get_previous(loop_id);
        }
        first_part_internal.push(true);
        if !Self::build_polygon_shape(
          rval,
          seen_concave,
          planet_model,
          &first_part_points,
          &first_part_internal,
          first_part_points.len() - 1,
          0,
          SidedPlane::with_side(
            check_edge.end_point,
            false,
            check_edge.start_point,
            the_point,
          )?,
          holes,
          test_point,
        )? {
          return Ok(false);
        }

        // Follow successors to form the other ring with its own internal return edge.
        let mut second_part_points = Vec::new();
        let mut second_part_internal = Vec::new();
        loop_id = edge_buffer.get_next(check_id);
        loop {
          let loop_edge = &edge_buffer.edges[loop_id];
          second_part_points.push(loop_edge.start_point);
          if ptr::eq(loop_edge.start_point, the_point) {
            break;
          }
          second_part_internal.push(loop_edge.is_internal);
          loop_id = edge_buffer.get_next(loop_id);
        }
        second_part_internal.push(true);
        if !Self::build_polygon_shape(
          rval,
          seen_concave,
          planet_model,
          &second_part_points,
          &second_part_internal,
          second_part_points.len() - 1,
          0,
          SidedPlane::with_side(
            check_edge.start_point,
            false,
            check_edge.end_point,
            the_point,
          )?,
          holes,
          test_point,
        )? {
          return Ok(false);
        }
        return Ok(true);
      }
    }
    // All candidate splits at the offending edges were degenerate.
    if found_bad_edge {
      return Err(TileError::TileException(
        "Could not tile polygon; found a pathological coplanarity that couldn't be addressed"
          .into(),
      ));
    }
    Self::make_concave_polygon(
      planet_model,
      rval,
      seen_concave,
      &edge_buffer,
      holes,
      test_point,
    )
  }

  /// Builds the one allowed concave remainder. A second remainder indicates
  /// that two edges of the input polygon intersect.
  fn make_concave_polygon(
    planet_model: &Arc<PlanetModel>,
    rval: &mut GeoCompositePolygon,
    seen_concave: &mut bool,
    edge_buffer: &EdgeBuffer<'_>,
    holes: &Holes,
    test_point: Option<&GeoPoint>,
  ) -> TileResult<bool> {
    if edge_buffer.size() == 0 {
      return Ok(true);
    }
    if *seen_concave {
      return Err(
        LuceneError::illegal_argument("Illegal polygon; polygon edges intersect each other").into(),
      );
    }
    *seen_concave = true;
    if edge_buffer.size() < 3 {
      return Err(
        LuceneError::illegal_argument("Illegal polygon; polygon edges intersect each other").into(),
      );
    }
    // Walk the live cycle in order. The tile constructor takes the closing
    // edge flag separately from the flags on the other edges.
    let mut points = Vec::with_capacity(edge_buffer.size());
    let mut internal_edges = Vec::with_capacity(edge_buffer.size() - 1);
    let mut edge_id = expect_invariant!(edge_buffer.pick_one(), "nonempty ring has a first edge");
    let mut is_internal = false;
    for i in 0..edge_buffer.size() {
      let edge = edge_buffer.edges[edge_id];
      points.push(edge.start_point.clone());
      if i < edge_buffer.size() - 1 {
        internal_edges.push(edge.is_internal);
      } else {
        is_internal = edge.is_internal;
      }
      edge_id = edge_buffer.get_next(edge_id);
    }
    (|| -> Result<bool> {
      // Test the tile without its holes before deciding which way the ring faces.
      if let Some(test_point) = test_point
        && holes.as_ref().is_some_and(|h| !h.is_empty())
      {
        let test_polygon = GeoConcavePolygon::with_shared_holes_and_internal_edges(
          planet_model.clone(),
          points,
          None,
          internal_edges,
          is_internal,
        )?;
        if test_polygon.is_within_vector(test_point)? {
          return Ok(false);
        }
        // The final tile uses the same vertices and edge flags as the test tile.
        (points, internal_edges) = test_polygon.into_parts();
      }
      let real_polygon = GeoConcavePolygon::with_shared_holes_and_internal_edges(
        planet_model.clone(),
        points,
        holes.clone(),
        internal_edges,
        is_internal,
      )?;
      if let Some(test_point) = test_point
        && holes.as_ref().is_none_or(|h| h.is_empty())
        && real_polygon.is_within_vector(test_point)?
      {
        return Ok(false);
      }
      rval.add_shape(real_polygon)?;
      Ok(true)
    })()
    .map_err(TileError::from_tile)
  }

  /// `Some(true)` means a tile was removed, `Some(false)` means this edge cannot
  /// start one, and `None` indicates that the test point fell inside the tile.
  fn find_convex_polygon(
    planet_model: &Arc<PlanetModel>,
    current_edge: usize,
    rval: &mut GeoCompositePolygon,
    edge_buffer: &mut EdgeBuffer<'_>,
    holes: &Holes,
    test_point: Option<&GeoPoint>,
  ) -> TileResult<Option<bool>> {
    // Track membership by edge ID. The first and last IDs delimit the ordered
    // section in the ring, independently of the iteration order of the set.
    let mut included_edges = HashSet::new();
    included_edges.insert(current_edge);
    let mut first_edge = current_edge;
    let mut last_edge = current_edge;

    // Extend the convex section forward while every new edge remains legal.
    loop {
      let first = edge_buffer.edges[first_edge];
      let last = edge_buffer.edges[last_edge];
      if ptr::eq(first.start_point, last.end_point) {
        break;
      }
      let new_id = edge_buffer.get_next(last_edge);
      let new_last = edge_buffer.edges[new_id];
      if Plane::are_points_coplanar(last.start_point, last.end_point, new_last.end_point)? {
        break;
      }
      // Numerically indistinguishable adjacent planes cannot bound a stable
      // tile, even when the three vertices passed the coplanarity check.
      if last.plane.is_functionally_identical(&new_last.plane) {
        return Err(TileError::TileException(PARALLEL_EDGES.into()));
      }
      if Self::is_within(new_last.end_point, edge_buffer, &included_edges)? {
        // Close the proposed tile with a temporary plane unless this extension
        // already meets the first vertex. Neither end may collapse into a line.
        let return_boundary = if !ptr::eq(first.start_point, new_last.end_point) {
          if Plane::are_points_coplanar(first.end_point, first.start_point, new_last.end_point)?
            || Plane::are_points_coplanar(
              first.start_point,
              new_last.end_point,
              new_last.start_point,
            )?
          {
            break;
          }
          Some(SidedPlane::new(
            first.end_point,
            first.start_point,
            new_last.end_point,
          )?)
        } else {
          None
        };
        // A new tile cannot contain any vertices from the rest of the ring.
        let mut found_point_inside = false;
        for id in edge_buffer.iter() {
          if !included_edges.contains(&id) && id != new_id {
            let edge = edge_buffer.edges[id];
            // Test both endpoints against the existing planes, the extension and
            // its closing plane. Skip the vertices shared with the candidate tile.
            if !ptr::eq(edge.start_point, new_last.end_point)
              && Self::is_within_extension(
                edge.start_point,
                edge_buffer,
                &included_edges,
                &new_last,
                return_boundary.as_ref(),
              )?
            {
              found_point_inside = true;
              break;
            }
            if !ptr::eq(edge.end_point, first.start_point)
              && Self::is_within_extension(
                edge.end_point,
                edge_buffer,
                &included_edges,
                &new_last,
                return_boundary.as_ref(),
              )?
            {
              found_point_inside = true;
              break;
            }
          }
        }
        if !found_point_inside {
          included_edges.insert(new_id);
          last_edge = new_id;
          continue;
        }
      }
      break;
    }

    // Extend the convex section backward while every new edge remains legal.
    loop {
      let first = edge_buffer.edges[first_edge];
      let last = edge_buffer.edges[last_edge];
      if ptr::eq(first.start_point, last.end_point) {
        break;
      }
      let new_id = edge_buffer.get_previous(first_edge);
      let new_first = edge_buffer.edges[new_id];
      if Plane::are_points_coplanar(new_first.start_point, new_first.end_point, first.end_point)? {
        break;
      }
      // Apply the same precision check at the leading end of the section.
      if first.plane.is_functionally_identical(&new_first.plane) {
        return Err(TileError::TileException(PARALLEL_EDGES.into()));
      }
      if Self::is_within(new_first.start_point, edge_buffer, &included_edges)? {
        // When extending backward, the closing plane runs from the old last
        // vertex to the proposed first vertex.
        let return_boundary = if !ptr::eq(last.end_point, new_first.start_point) {
          if Plane::are_points_coplanar(last.start_point, last.end_point, new_first.start_point)?
            || Plane::are_points_coplanar(
              last.end_point,
              new_first.start_point,
              new_first.end_point,
            )?
          {
            break;
          }
          Some(SidedPlane::new(
            last.start_point,
            last.end_point,
            new_first.start_point,
          )?)
        } else {
          None
        };
        // A new tile cannot contain any vertices from the rest of the ring.
        let mut found_point_inside = false;
        for id in edge_buffer.iter() {
          if !included_edges.contains(&id) && id != new_id {
            let edge = edge_buffer.edges[id];
            if !ptr::eq(edge.start_point, last.end_point)
              && Self::is_within_extension(
                edge.start_point,
                edge_buffer,
                &included_edges,
                &new_first,
                return_boundary.as_ref(),
              )?
            {
              found_point_inside = true;
              break;
            }
            if !ptr::eq(edge.end_point, new_first.start_point)
              && Self::is_within_extension(
                edge.end_point,
                edge_buffer,
                &included_edges,
                &new_first,
                return_boundary.as_ref(),
              )?
            {
              found_point_inside = true;
              break;
            }
          }
        }
        if !found_point_inside {
          included_edges.insert(new_id);
          first_edge = new_id;
          continue;
        }
      }
      break;
    }

    // One edge and its reverse enclose no area.
    if included_edges.len() < 2 {
      return Ok(Some(false));
    }
    let mut points = Vec::with_capacity(included_edges.len() + 1);
    let mut internal_edges = Vec::with_capacity(included_edges.len());
    let first = edge_buffer.edges[first_edge];
    let last = edge_buffer.edges[last_edge];
    let return_is_internal;
    if ptr::eq(first.start_point, last.end_point) {
      // The polygon is closed, so the whole ring is convex.
      // A closed cycle of two edges is also degenerate.
      if included_edges.len() < 3 {
        return Ok(Some(false));
      }
      if first.plane.is_functionally_identical(&last.plane) {
        return Err(TileError::TileException(PARALLEL_EDGES.into()));
      }
      // Follow the live links to recover vertex order. The last edge returns
      // to the first vertex and supplies the separate closing flag.
      let mut id = first_edge;
      points.push(first.start_point.clone());
      while id != last_edge {
        let edge = edge_buffer.edges[id];
        points.push(edge.end_point.clone());
        internal_edges.push(edge.is_internal);
        id = edge_buffer.get_next(id);
      }
      return_is_internal = last.is_internal;
      edge_buffer.clear();
    } else {
      // Replace the convex section by its return edge, oriented towards the remaining polygon.
      let return_sided_plane =
        SidedPlane::with_side(first.end_point, false, first.start_point, last.end_point)?;
      let return_edge = Edge {
        start_point: first.start_point,
        end_point: last.end_point,
        plane: return_sided_plane,
        is_internal: true,
      };
      // A closing plane too close to either adjacent plane makes this
      // decomposition unstable. Let the caller try the complex polygon path.
      if return_edge.plane.is_functionally_identical(&last.plane)
        || return_edge.plane.is_functionally_identical(&first.plane)
      {
        return Err(TileError::TileException(PARALLEL_EDGES.into()));
      }
      let mut edges = Vec::with_capacity(included_edges.len());
      return_is_internal = true;
      let mut id = first_edge;
      points.push(first.start_point.clone());
      loop {
        let edge = edge_buffer.edges[id];
        points.push(edge.end_point.clone());
        internal_edges.push(edge.is_internal);
        edges.push(id);
        if id == last_edge {
          break;
        }
        id = edge_buffer.get_next(id);
      }
      // The remaining ring retains only the diagonal. Both pieces treat
      // that shared edge as internal.
      edge_buffer.replace(&edges, return_edge);
    }

    (|| -> Result<Option<bool>> {
      // Test the tile without its holes before deciding which way the ring faces.
      if let Some(test_point) = test_point
        && holes.as_ref().is_some_and(|h| !h.is_empty())
      {
        let test_polygon = GeoConvexPolygon::with_shared_holes_and_internal_edges(
          planet_model.clone(),
          points,
          None,
          internal_edges,
          return_is_internal,
        )?;
        if test_polygon.is_within_vector(test_point)? {
          return Ok(None);
        }
        // The final tile uses the same vertices and edge flags as the test tile.
        (points, internal_edges) = test_polygon.into_parts();
      }
      let real_polygon = GeoConvexPolygon::with_shared_holes_and_internal_edges(
        planet_model.clone(),
        points,
        holes.clone(),
        internal_edges,
        return_is_internal,
      )?;
      if let Some(test_point) = test_point
        && holes.as_ref().is_none_or(|h| h.is_empty())
        && real_polygon.is_within_vector(test_point)?
      {
        return Ok(None);
      }
      rval.add_shape(real_polygon)?;
      Ok(Some(true))
    })()
    .map_err(TileError::from_tile)
  }

  /// Tests the proposed extension and return edge before the existing tile.
  fn is_within_extension(
    point: &GeoPoint,
    buffer: &EdgeBuffer<'_>,
    edge_set: &HashSet<usize>,
    extension: &Edge<'_>,
    return_boundary: Option<&SidedPlane>,
  ) -> Result<bool> {
    if !extension.plane.is_within_vector(point)? {
      return Ok(false);
    }
    if let Some(boundary) = return_boundary
      && !boundary.is_within_vector(point)?
    {
      return Ok(false);
    }
    Self::is_within(point, buffer, edge_set)
  }

  /// Requires every included edge to accept the point.
  fn is_within(
    point: &GeoPoint,
    buffer: &EdgeBuffer<'_>,
    edge_set: &HashSet<usize>,
  ) -> Result<bool> {
    for &edge in edge_set {
      if !buffer.edges[edge].plane.is_within_vector(point)? {
        return Ok(false);
      }
    }
    Ok(true)
  }

  /// Wraps an index across the closing edge of a ring.
  fn get_legal_index(mut index: isize, size: usize) -> usize {
    while index < 0 {
      index += size as isize;
    }
    while index >= size as isize {
      index -= size as isize;
    }
    index as usize
  }
}

// Edges have identity independent of their endpoints. A slot is never reused, so
// the links can change without invalidating the identities in an included-edge set.
#[derive(Clone, Copy)]
struct Edge<'a> {
  start_point: &'a GeoPoint,
  end_point: &'a GeoPoint,
  plane: SidedPlane,
  /// A shared edge between tiles is excluded from exterior intersection tests.
  is_internal: bool,
}

/// Traverses the live circular links once, starting at the current anchor.
struct EdgeBufferIterator<'a> {
  next_edges: &'a [usize],
  /// Anchor used to detect a complete traversal of the ring.
  first_edge: Option<usize>,
  /// Next edge to yield, or `None` once the traversal returns to the anchor.
  current_edge: Option<usize>,
}
impl Iterator for EdgeBufferIterator<'_> {
  type Item = usize;
  fn next(&mut self) -> Option<usize> {
    let rval = self.current_edge?;
    self.current_edge = Some(self.next_edges[rval]);
    if self.current_edge == self.first_edge {
      self.current_edge = None;
    }
    Some(rval)
  }
}

/// A circular doubly linked ring of edges. Stable slot indices carry edge
/// identity independently of the coordinates of the two endpoints.
struct EdgeBuffer<'a> {
  /// Any live edge can anchor a traversal. An empty ring has no anchor.
  one_edge: Option<usize>,
  /// Slots are appended as tiles introduce diagonals. Removed edges stay allocated.
  edges: Vec<Edge<'a>>,
  /// Predecessor of each live edge, indexed by its slot in `edges`.
  previous_edges: Vec<usize>,
  /// Successor of each live edge, indexed by its slot in `edges`.
  next_edges: Vec<usize>,
  /// Number of edges still linked into the ring.
  size: usize,
}

impl<'a> EdgeBuffer<'a> {
  /// Follows the ordered vertices from the given plane. Each new plane must
  /// see the previous vertex on the side selected by its predecessor.
  fn new<P: AsRef<GeoPoint>>(
    point_list: &'a [P],
    internal_edges: &[bool],
    start_plane_start_index: usize,
    start_plane_end_index: usize,
    start_plane: SidedPlane,
  ) -> Result<Self> {
    let start_edge = Edge {
      start_point: point_list[start_plane_start_index].as_ref(),
      end_point: point_list[start_plane_end_index].as_ref(),
      plane: start_plane,
      is_internal: internal_edges
        .get(start_plane_start_index)
        .copied()
        .unwrap_or(false),
    };
    let mut edges = Vec::with_capacity(point_list.len());
    let mut previous_edges = Vec::with_capacity(point_list.len());
    let mut next_edges = Vec::with_capacity(point_list.len());
    edges.push(start_edge);
    previous_edges.push(0);
    next_edges.push(0);
    let mut current = 0;
    let mut end_index = start_plane_end_index;
    loop {
      let current_edge = edges[current];
      if ptr::eq(current_edge.end_point, start_edge.start_point) {
        // Link the last edge back to the initial edge in both directions.
        previous_edges[0] = current;
        next_edges[current] = 0;
        break;
      }
      let start_index = end_index;
      end_index += 1;
      if end_index >= point_list.len() {
        end_index -= point_list.len();
      }
      let new_point = point_list[end_index].as_ref();
      // Propagate the siding across the shared vertex. The old start must
      // lie inside the new plane exactly when the new end lies inside the old one.
      let is_new_point_within = current_edge.plane.is_within_vector(new_point)?;
      let point_to_present = current_edge.start_point;
      let new_plane = SidedPlane::with_side(
        point_to_present,
        is_new_point_within,
        point_list[start_index].as_ref(),
        new_point,
      )?;
      let new_edge = Edge {
        start_point: point_list[start_index].as_ref(),
        end_point: point_list[end_index].as_ref(),
        plane: new_plane,
        is_internal: internal_edges.get(start_index).copied().unwrap_or(false),
      };
      previous_edges.push(current);
      next_edges[current] = edges.len();
      next_edges.push(0);
      current = edges.len();
      edges.push(new_edge);
    }
    Ok(Self {
      one_edge: Some(0),
      size: edges.len(),
      edges,
      previous_edges,
      next_edges,
    })
  }

  /// Verifies the circular links and shared endpoints. Removed slots stay
  /// allocated, so only the live cycle contributes to the edge count.
  #[allow(dead_code)]
  fn verify(&self) -> Result<()> {
    if self.edges.len() != self.previous_edges.len() || self.edges.len() != self.next_edges.len() {
      return Err(LuceneError::illegal_state("broken structure"));
    }
    let mut count = 0;
    for e in self.iter() {
      let previous = self.get_previous(e);
      let next = self.get_next(e);
      if !ptr::eq(self.edges[e].end_point, self.edges[next].start_point)
        || !ptr::eq(self.edges[e].start_point, self.edges[previous].end_point)
        || self.get_next(previous) != e
        || self.get_previous(next) != e
        || count >= self.size
      {
        return Err(LuceneError::illegal_state("broken structure"));
      }
      count += 1;
    }
    if count != self.size {
      return Err(LuceneError::illegal_state("broken structure"));
    }
    Ok(())
  }

  /// Returns the live predecessor, wrapping around the ring.
  fn get_previous(&self, current: usize) -> usize {
    self.previous_edges[current]
  }
  /// Returns the live successor, wrapping around the ring.
  fn get_next(&self, current: usize) -> usize {
    self.next_edges[current]
  }

  /// Splices the return edge into the ring and moves the iterator anchor
  /// if it belonged to the removed section.
  fn replace(&mut self, remove_list: &[usize], new_edge: Edge<'a>) {
    let previous = self.get_previous(remove_list[0]);
    let next = self.get_next(remove_list[remove_list.len() - 1]);
    let new_id = self.edges.len();
    self.edges.push(new_edge);
    self.previous_edges.push(previous);
    self.next_edges[previous] = new_id;
    self.previous_edges[next] = new_id;
    self.next_edges.push(next);
    for &edge in remove_list {
      if Some(edge) == self.one_edge {
        self.one_edge = Some(new_id);
      }
    }
    self.size = self.size + 1 - remove_list.len();
  }

  /// Removes the entire ring once a convex tile consumes all remaining edges.
  fn clear(&mut self) {
    self.edges.clear();
    self.previous_edges.clear();
    self.next_edges.clear();
    self.one_edge = None;
    self.size = 0;
  }
  /// Returns the number of edges that remain available for tiling.
  fn size(&self) -> usize {
    self.size
  }
  /// Visits every remaining edge once in ring order.
  fn iter(&self) -> EdgeBufferIterator<'_> {
    let current_edge = self.pick_one();
    EdgeBufferIterator {
      next_edges: &self.next_edges,
      first_edge: current_edge,
      current_edge,
    }
  }
  /// Picks a live edge from which to start a new pass.
  fn pick_one(&self) -> Option<usize> {
    self.one_edge
  }
}

/// Endpoints retained after merging coplanar runs. A flat list avoids a recursive
/// walk or drop for rings with many vertices.
struct SafePath<'a> {
  points: Vec<&'a GeoPoint>,
}
impl SafePath<'_> {
  /// Copies the endpoints in reverse and then restores forward ring order.
  fn fill_in_list(&self, point_list: &mut Vec<GeoPoint>) {
    point_list.extend(self.points.iter().rev().map(|point| (*point).clone()));
    point_list.reverse();
  }
}

const PARALLEL_EDGES: &str =
  "Two adjacent edge planes are effectively parallel despite filtering; give up on tiling";
#[derive(Debug)]
pub(crate) enum TileError {
  /// A precision or tiling failure for which the caller can try an edge index.
  TileException(String),
  /// An error that must propagate without attempting another representation.
  Failure(LuceneError),
}
type TileResult<T> = std::result::Result<T, TileError>;
impl From<LuceneError> for TileError {
  fn from(error: LuceneError) -> Self {
    Self::Failure(error)
  }
}
impl TileError {
  fn from_tile(error: LuceneError) -> Self {
    if let LuceneErrorKind::IllegalArgument(e) = error.kind() {
      Self::TileException(e.message.clone())
    } else {
      Self::Failure(error)
    }
  }
}

fn point_list_string(points: &[GeoPoint]) -> String {
  format!(
    "[{}]",
    points
      .iter()
      .map(ToString::to_string)
      .collect::<Vec<_>>()
      .join(", ")
  )
}
