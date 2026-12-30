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
use crate::core::geo::component2d::Component2D;
use crate::core::geo::geo_encoding_utils::GeoEncodingUtils;
use crate::core::geo::lat_lon_geometry;
use crate::core::geo::polygon::Polygon;
use crate::core::geo::polygon2d::create_from_polygon;
use crate::core::index::point_values::Relation;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::geo::geo_test_util::GeoTestUtil;
use crate::test_framework::core::util::lucene_test_case::{at_least, random};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;

/// Tests two-dimensional polygon containment and intersection.
#[allow(dead_code)] // for quick search
struct TestPolygon2D;
/// Tests three nested boxes forming an outer polygon, a hole and an island.
#[test]
fn test_multi_polygon() -> Result<()> {
  let hole = Polygon::new(
    vec![-10.0, -10.0, 10.0, 10.0, -10.0],
    vec![-10.0, 10.0, 10.0, -10.0, -10.0],
    vec![],
  )?;
  let outer = Polygon::new(
    vec![-50.0, -50.0, 50.0, 50.0, -50.0],
    vec![-50.0, 50.0, 50.0, -50.0, -50.0],
    vec![hole],
  )?;
  let island = Polygon::new(
    vec![-5.0, -5.0, 5.0, 5.0, -5.0],
    vec![-5.0, 5.0, 5.0, -5.0, -5.0],
    vec![],
  )?;
  let polygon = lat_lon_geometry::create(&[outer, island])?;

  // Test a point on the island, in the hole, on the mainland, and in the ocean.
  assert!(polygon.contains(-2.0, 2.0));
  assert!(!polygon.contains(-6.0, 6.0));
  assert!(polygon.contains(-25.0, 25.0));
  assert!(!polygon.contains(-51.0, 51.0));

  // Check boxes in the same four regions. In general relate may conservatively
  // return CellCrossesQuery, but these boxes have unambiguous classifications.
  assert_eq!(
    Relation::CellInsideQuery,
    polygon.relate(-2.0, 2.0, -2.0, 2.0)?
  );
  assert_eq!(
    Relation::CellOutsideQuery,
    polygon.relate(6.0, 7.0, 6.0, 7.0)?
  );
  assert_eq!(
    Relation::CellInsideQuery,
    polygon.relate(24.0, 25.0, 24.0, 25.0)?
  );
  assert_eq!(
    Relation::CellOutsideQuery,
    polygon.relate(51.0, 52.0, 51.0, 52.0)?
  );
  // This box encloses the entire polygon.
  assert_eq!(
    Relation::CellCrossesQuery,
    polygon.relate(-60.0, 60.0, -60.0, 60.0)?
  );
  // The first two boxes straddle the outer and hole boundaries. The last
  // touches the island at (5, 5). All three are classified as crossing.
  assert_eq!(
    Relation::CellCrossesQuery,
    polygon.relate(49.0, 51.0, 49.0, 51.0)?
  );
  assert_eq!(
    Relation::CellCrossesQuery,
    polygon.relate(9.0, 11.0, 9.0, 11.0)?
  );
  assert_eq!(
    Relation::CellCrossesQuery,
    polygon.relate(5.0, 6.0, 5.0, 6.0)?
  );

  Ok(())
}
#[test]
fn test_pac_man() -> Result<()> {
  // Make a concave polygon with a wedge cut out of its right side.
  let px = vec![
    0.0, 10.0, 10.0, 0.0, -8.0, -10.0, -8.0, 0.0, 10.0, 10.0, 0.0,
  ];
  let py = vec![0.0, 5.0, 9.0, 10.0, 9.0, 0.0, -9.0, -10.0, -9.0, -5.0, 0.0];

  // The arguments to relate put x in [−1, 1] and y in [2, 11]. This cell
  // crosses the top of the polygon.
  let x_min = 2.0;
  let x_max = 11.0;
  let y_min = -1.0;
  let y_max = 1.0;

  let polygon = create_from_polygon(&Polygon::new(py, px, vec![])?)?;
  assert_eq!(
    Relation::CellCrossesQuery,
    polygon.relate(y_min, y_max, x_min, x_max)?
  );
  Ok(())
}

#[test]
fn test_bounding_box() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    let polygon = create_from_polygon(&GeoTestUtil::next_polygon(&mut random)?)?;

    for _ in 0..100 {
      let latitude = GeoTestUtil::next_latitude(&mut random);
      let longitude = GeoTestUtil::next_longitude(&mut random);
      // Every point inside the polygon must also lie in its bounding box.
      if polygon.contains(longitude, latitude) {
        assert!(latitude >= polygon.get_min_y() && latitude <= polygon.get_max_y());
        assert!(longitude >= polygon.get_min_x() && longitude <= polygon.get_max_x());
      }
    }
  }
  Ok(())
}
#[test]
fn test_bounding_box_edge_cases() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    let polygon = GeoTestUtil::next_polygon(&mut random)?;
    let impl_ = create_from_polygon(&polygon)?;

    // Target the bounding box by sampling near the polygon.
    for _ in 0..100 {
      let point = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;
      let latitude = point[0];
      let longitude = point[1];
      // Test accepted points against the original polygon's bounds.
      if impl_.contains(longitude, latitude) {
        assert!(latitude >= polygon.min_lat && latitude <= polygon.max_lat);
        assert!(longitude >= polygon.min_lon && longitude <= polygon.max_lon);
      }
    }
  }
  Ok(())
}

/// Every point sampled inside a box contained in the polygon must also lie in the polygon.
#[test]
fn test_contains_random() -> Result<()> {
  let mut random = random();
  let iters = at_least(&mut random, 50);
  for _ in 0..iters {
    let polygon = GeoTestUtil::next_polygon(&mut random)?;
    let impl_ = create_from_polygon(&polygon)?;

    for _ in 0..100 {
      let rectangle = GeoTestUtil::next_box_near(&mut random, &polygon)?;
      // A conservative classification may miss a contained box. Check only
      // boxes that the polygon reports as entirely inside.
      if impl_.relate(
        rectangle.min_lat,
        rectangle.max_lat,
        rectangle.min_lon,
        rectangle.max_lon,
      )? == Relation::CellInsideQuery
      {
        // Sampling near a box can land outside it. Check both coordinates
        // before asserting containment.
        for _ in 0..500 {
          let point = GeoTestUtil::next_point_near(&mut random, &rectangle)?;
          let latitude = point[0];
          let longitude = point[1];
          if latitude >= rectangle.min_lat
            && latitude <= rectangle.max_lat
            && longitude >= rectangle.min_lon
            && longitude <= rectangle.max_lon
          {
            assert!(impl_.contains(latitude, longitude));
          }
        }
        // Repeat near the polygon boundary, again restricting checks to the box.
        for _ in 0..100 {
          let point = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;
          let latitude = point[0];
          let longitude = point[1];
          if latitude >= rectangle.min_lat
            && latitude <= rectangle.max_lat
            && longitude >= rectangle.min_lon
            && longitude <= rectangle.max_lon
          {
            assert!(impl_.contains(latitude, longitude));
          }
        }
      }
    }
  }
  Ok(())
}
/// Sample ten boxes near each random polygon. For boxes classified as
/// entirely inside, check nearby points that fall within the box.
#[test]
fn test_contains_edge_cases() -> Result<()> {
  let mut random = random();
  for _ in 0..1000 {
    let polygon = GeoTestUtil::next_polygon(&mut random)?;
    let impl_ = create_from_polygon(&polygon)?;

    for _ in 0..10 {
      let rectangle = GeoTestUtil::next_box_near(&mut random, &polygon)?;
      // A conservative answer is allowed. Only CellInsideQuery guarantees
      // containment of every point in this box.
      if impl_.relate(
        rectangle.min_lon,
        rectangle.max_lon,
        rectangle.min_lat,
        rectangle.max_lat,
      )? == Relation::CellInsideQuery
      {
        // Nearby samples can fall outside the box, so filter them by its bounds.
        for _ in 0..100 {
          let point = GeoTestUtil::next_point_near(&mut random, &rectangle)?;
          let latitude = point[0];
          let longitude = point[1];
          if latitude >= rectangle.min_lat
            && latitude <= rectangle.max_lat
            && longitude >= rectangle.min_lon
            && longitude <= rectangle.max_lon
          {
            assert!(impl_.contains(longitude, latitude));
          }
        }
        // Also probe near the polygon itself, keeping only points in the box.
        for _ in 0..20 {
          let point = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;
          let latitude = point[0];
          let longitude = point[1];
          if latitude >= rectangle.min_lat
            && latitude <= rectangle.max_lat
            && longitude >= rectangle.min_lon
            && longitude <= rectangle.max_lon
          {
            assert!(impl_.contains(longitude, latitude));
          }
        }
      }
    }
  }
  Ok(())
}

/// No point sampled in a box disjoint from the polygon may lie in the polygon.
#[test]
fn test_intersect_random() -> Result<()> {
  let mut random = random();
  let iters = at_least(&mut random, 10);
  for _ in 0..iters {
    let polygon = GeoTestUtil::next_polygon(&mut random)?;
    let impl_ = create_from_polygon(&polygon)?;

    let inner_iters = at_least(&mut random, 10);
    for _ in 0..inner_iters {
      let rectangle = GeoTestUtil::next_box_near(&mut random, &polygon)?;
      // A conservative intersection is allowed. A definite miss rules out
      // every point inside the box.
      if impl_.relate(
        rectangle.min_lon,
        rectangle.max_lon,
        rectangle.min_lat,
        rectangle.max_lat,
      )? == Relation::CellOutsideQuery
      {
        // Points generated near the rectangle can fall outside it.
        for _ in 0..1000 {
          let point = GeoTestUtil::next_point_near(&mut random, &rectangle)?;
          let latitude = point[0];
          let longitude = point[1];
          if latitude >= rectangle.min_lat
            && latitude <= rectangle.max_lat
            && longitude >= rectangle.min_lon
            && longitude <= rectangle.max_lon
          {
            assert!(!impl_.contains(longitude, latitude));
          }
        }
        // Check points near the polygon too, after verifying they lie in the box.
        for _ in 0..100 {
          let point = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;
          let latitude = point[0];
          let longitude = point[1];
          if latitude >= rectangle.min_lat
            && latitude <= rectangle.max_lat
            && longitude >= rectangle.min_lon
            && longitude <= rectangle.max_lon
          {
            assert!(!impl_.contains(longitude, latitude));
          }
        }
      }
    }
  }
  Ok(())
}
/// Sample ten boxes near each random polygon. A definite miss means that
/// no point in the box may be contained in the polygon.
#[test]
fn test_intersect_edge_cases() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    let polygon = GeoTestUtil::next_polygon(&mut random)?;
    let impl_ = create_from_polygon(&polygon)?;

    for _ in 0..10 {
      let rectangle = GeoTestUtil::next_box_near(&mut random, &polygon)?;
      // Test only definite misses. A crossing classification may be conservative.
      if impl_.relate(
        rectangle.min_lon,
        rectangle.max_lon,
        rectangle.min_lat,
        rectangle.max_lat,
      )? == Relation::CellOutsideQuery
      {
        // Filter nearby points against the exact rectangle bounds.
        for _ in 0..100 {
          let point = GeoTestUtil::next_point_near(&mut random, &rectangle)?;
          let latitude = point[0];
          let longitude = point[1];
          if latitude >= rectangle.min_lat
            && latitude <= rectangle.max_lat
            && longitude >= rectangle.min_lon
            && longitude <= rectangle.max_lon
          {
            assert!(!impl_.contains(longitude, latitude));
          }
        }
        // Repeat near the polygon boundary and keep only points in the box.
        for _ in 0..50 {
          let point = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;
          let latitude = point[0];
          let longitude = point[1];
          if latitude >= rectangle.min_lat
            && latitude <= rectangle.max_lat
            && longitude >= rectangle.min_lon
            && longitude <= rectangle.max_lon
          {
            assert!(!impl_.contains(longitude, latitude));
          }
        }
      }
    }
  }
  Ok(())
}
/// Checks containment at the polygon boundary.
#[test]
fn test_edge_insideness() -> Result<()> {
  let poly = create_from_polygon(&Polygon::new(
    vec![-2.0, -2.0, 2.0, 2.0, -2.0],
    vec![-2.0, 2.0, 2.0, -2.0, -2.0],
    vec![],
  )?)?;
  // All four corners of the closed square are included.
  assert!(poly.contains(-2.0, -2.0));
  assert!(poly.contains(2.0, -2.0));
  assert!(poly.contains(-2.0, 2.0));
  assert!(poly.contains(2.0, 2.0));
  // Check three interior points on the bottom edge.
  assert!(poly.contains(-1.0, -2.0));
  assert!(poly.contains(0.0, -2.0));
  assert!(poly.contains(1.0, -2.0));
  // Check the same x coordinates on the top edge.
  assert!(poly.contains(-1.0, 2.0));
  assert!(poly.contains(0.0, 2.0));
  assert!(poly.contains(1.0, 2.0));
  // Check three interior points on the right edge.
  assert!(poly.contains(2.0, -1.0));
  assert!(poly.contains(2.0, 0.0));
  assert!(poly.contains(2.0, 1.0));
  // Check the same y coordinates on the left edge.
  assert!(poly.contains(-2.0, -1.0));
  assert!(poly.contains(-2.0, 0.0));
  assert!(poly.contains(-2.0, 1.0));
  Ok(())
}

/// Checks containment and intersection for degenerate triangles on the
/// diagonal of a square, including segments that extend past its corners.
#[test]
fn test_intersects_same_edge() -> Result<()> {
  let poly = create_from_polygon(&Polygon::new(
    vec![-2.0, -2.0, 2.0, 2.0, -2.0],
    vec![-2.0, 2.0, 2.0, -2.0, -2.0],
    vec![],
  )?)?;
  // Repeated vertices collapse the triangles to lines entirely inside
  // the square or joining opposite corners.
  assert!(poly.contains_triangle_values(-1.0, -1.0, 1.0, 1.0, -1.0, -1.0));
  assert!(poly.contains_triangle_values(-2.0, -2.0, 2.0, 2.0, -2.0, -2.0));
  assert!(poly.intersects_triangle_values(-1.0, -1.0, 1.0, 1.0, -1.0, -1.0));
  assert!(poly.intersects_triangle_values(-2.0, -2.0, 2.0, 2.0, -2.0, -2.0));

  // Lines extending beyond the square intersect it but are not contained.
  assert!(!poly.contains_triangle_values(-4.0, -4.0, 4.0, 4.0, -4.0, -4.0));
  assert!(!poly.contains_triangle_values(-2.0, -2.0, 4.0, 4.0, 4.0, 4.0));
  assert!(poly.intersects_triangle_values(-4.0, -4.0, 4.0, 4.0, -4.0, -4.0));
  assert!(poly.intersects_triangle_values(-2.0, -2.0, 4.0, 4.0, 4.0, 4.0));

  // Collinear triangles can extend outside even when two vertices are inside.
  assert!(!poly.contains_triangle_values(-1.0, -1.0, 3.0, 3.0, 1.0, 1.0));
  assert!(!poly.contains_triangle_values(-2.0, -2.0, 3.0, 3.0, 2.0, 2.0));
  assert!(poly.intersects_triangle_values(-1.0, -1.0, 3.0, 3.0, 1.0, 1.0));
  assert!(poly.intersects_triangle_values(-2.0, -2.0, 3.0, 3.0, 2.0, 2.0));

  // Extend past the upper-right corner, starting either outside the
  // opposite corner or exactly on it.
  assert!(!poly.contains_triangle_values(-4.0, -4.0, 7.0, 7.0, 4.0, 4.0));
  assert!(!poly.contains_triangle_values(-2.0, -2.0, 7.0, 7.0, 4.0, 4.0));
  assert!(poly.intersects_triangle_values(-4.0, -4.0, 7.0, 7.0, 4.0, 4.0));
  assert!(poly.intersects_triangle_values(-2.0, -2.0, 7.0, 7.0, 4.0, 4.0));
  Ok(())
}

/// Compares point containment with the original reference algorithm.
#[test]
fn test_contains_against_original() -> Result<()> {
  let mut random = random();
  let iters = at_least(&mut random, 100);
  for _ in 0..iters {
    let mut polygon = GeoTestUtil::next_polygon(&mut random)?;
    // The reference check requires a polygon without holes.
    while !polygon.get_holes().is_empty() {
      polygon = GeoTestUtil::next_polygon(&mut random)?;
    }
    let impl_ = create_from_polygon(&polygon)?;

    // The reference takes latitude first and the component takes x first.
    // These calls both use the sample’s first coordinate as x and its second
    // as y, reversing the latitude/longitude sample’s usual axis assignment.
    for _ in 0..1000 {
      let point = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;
      let latitude = point[0];
      let longitude = point[1];
      let expected = GeoTestUtil::contains_slowly(&polygon, longitude, latitude);
      assert_eq!(expected, impl_.contains(latitude, longitude));
    }
  }
  Ok(())
}

#[test]
fn test_relate_triangle() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    let polygon = GeoTestUtil::next_polygon(&mut random)?;
    let impl_ = create_from_polygon(&polygon)?;

    // Generate all three vertices near the polygon.
    for _ in 0..100 {
      let a = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;
      let b = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;
      let c = GeoTestUtil::next_point_near_polygon(&mut random, &polygon)?;

      // A single vertex inside the polygon guarantees an intersection.
      if impl_.contains(a[1], a[0]) || impl_.contains(b[1], b[0]) || impl_.contains(c[1], c[0]) {
        assert!(impl_.intersects_triangle_values(a[1], a[0], b[1], b[0], c[1], c[0]));
      }
    }
  }
  Ok(())
}

#[test]
fn test_relate_triangle_contains_polygon() -> Result<()> {
  let polygon = Polygon::new(
    vec![0.0, 0.0, 1.0, 1.0, 0.0],
    vec![0.0, 1.0, 1.0, 0.0, 0.0],
    vec![],
  )?;
  let impl_ = create_from_polygon(&polygon)?;
  assert!(impl_.intersects_triangle_values(-10.0, -1.0, 2.0, -1.0, 10.0, 10.0));
  Ok(())
}

#[test]
fn test_relate_triangle_edge_cases() -> Result<()> {
  let mut random = random();
  for _ in 0..100 {
    // Choose a radius from 1 to 100 km and vary the number of vertices.
    let random_radius = random.random_range(1000..=100000);
    let num_vertices = random.random_range(100..=1000);
    let polygon =
      GeoTestUtil::create_regular_polygon(0.0, 0.0, random_radius as f64, num_vertices)?;
    let impl_ = create_from_polygon(&polygon)?;

    // Form triangles from the center and consecutive vertices, stopping
    // before the closing edge. Each triangle must intersect the polygon.
    for j in 1..num_vertices {
      let a = [0.0, 0.0];
      let b = [polygon.get_poly_lat(j - 1), polygon.get_poly_lon(j - 1)];
      let c = if random.random_bool(0.5) {
        [polygon.get_poly_lat(j), polygon.get_poly_lon(j)]
      } else {
        // Half the time, repeat the center to test a degenerate triangle.
        [a[0], a[1]]
      };
      assert!(impl_.intersects_triangle_values(a[0], a[1], b[0], b[1], c[0], c[1]));
    }
  }
  Ok(())
}

#[test]
fn test_line_crossing_polygon_points() -> Result<()> {
  let p = Polygon::new(
    vec![0.0, -1.0, 0.0, 1.0, 0.0],
    vec![-1.0, 0.0, 1.0, 0.0, -1.0],
    vec![],
  )?;
  let polygon2d = create_from_polygon(&p)?;
  let intersects = polygon2d.intersects_triangle_values(
    GeoEncodingUtils::decode_longitude(GeoEncodingUtils::encode_longitude(-1.5)?),
    GeoEncodingUtils::decode_latitude(GeoEncodingUtils::encode_latitude(0.0)?),
    GeoEncodingUtils::decode_longitude(GeoEncodingUtils::encode_longitude(1.5)?),
    GeoEncodingUtils::decode_latitude(GeoEncodingUtils::encode_latitude(0.0)?),
    GeoEncodingUtils::decode_longitude(GeoEncodingUtils::encode_longitude(-1.5)?),
    GeoEncodingUtils::decode_latitude(GeoEncodingUtils::encode_latitude(0.0)?),
  );
  assert!(intersects);
  Ok(())
}

#[test]
fn test_random_line_crossing_polygon() -> Result<()> {
  let mut random = random();
  let p = GeoTestUtil::create_regular_polygon(
    0.0,
    0.0,
    1000_f64,
    TestUtil::next_usize(&mut random, 100, 10000),
  )?;
  let polygon2d = create_from_polygon(&p)?;
  for _ in 0..1000 {
    let longitude = GeoTestUtil::next_longitude(&mut random);
    let latitude = GeoTestUtil::next_latitude(&mut random);
    let intersects = polygon2d.intersects_triangle_values(
      GeoEncodingUtils::decode_longitude(GeoEncodingUtils::encode_longitude(-longitude)?),
      GeoEncodingUtils::decode_latitude(GeoEncodingUtils::encode_latitude(-latitude)?),
      GeoEncodingUtils::decode_longitude(GeoEncodingUtils::encode_longitude(longitude)?),
      GeoEncodingUtils::decode_latitude(GeoEncodingUtils::encode_latitude(latitude)?),
      GeoEncodingUtils::decode_longitude(GeoEncodingUtils::encode_longitude(-longitude)?),
      GeoEncodingUtils::decode_latitude(GeoEncodingUtils::encode_latitude(-latitude)?),
    );
    assert!(intersects);
  }
  Ok(())
}
