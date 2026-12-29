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
//! Shapes on a sphere or ellipsoid implemented with three-dimensional planar geometry.
//! Originally contributed as Geo3D, this geometry is independent of field and query APIs.
//!
//! A [planet model](planet_model::PlanetModel) defines the surface in Cartesian
//! coordinates centered on the planet. The positive Z axis passes through the
//! north pole. Latitude, longitude and angular distances are measured in radians.
//!
//! A [plane](plane::Plane) cuts the surface along a curve. A shape can use
//! [membership constraints](membership::Membership) to select the arc that
//! forms one of its edges. Intersections of adjoining edges give candidate
//! corners. Both the corners and the extrema along the arcs contribute to
//! [geographic](lat_lon_bounds::LatLonBounds) or [Cartesian](xyz_bounds::XYZBounds)
//! bounds.
//!
//! A [distance style](distance_style::DistanceStyle) determines how to measure
//! the distance to a point or a bounded arc. A [composite](geo_base_composite_shape::GeoBaseCompositeShape)
//! tests membership against the union of its members and keeps their individual
//! boundaries for intersection and distance tests.
//!
//! The [bounding box factory](geo_bbox_factory::GeoBBoxFactory) selects a
//! rectangle, zone, slice, line, point or the whole world from its angular
//! limits. Longitude intervals can cross the date line.
//!
//! The [circle factory](geo_circle_factory::GeoCircleFactory) uses a single
//! plane for a standard circle or a series of bounded planes for a specified
//! surface distance and accuracy. An [S2 cell](geo_s2_shape::GeoS2Shape)
//! is a convex polygon with four edges.
//!
//! The [solid factory](xyz_solid_factory::XYZSolidFactory) clips the planet
//! to three Cartesian intervals. A solid can degenerate to a plane, a line
//! or a point. It supports area relationships but has no shape boundary API.
//!
//! The [path factory](geo_path_factory::GeoPathFactory) joins successive points
//! with arcs. Paths narrower than the angular resolution consist only of their
//! center line.
pub mod arc_distance;
pub mod base_planet_object;
pub mod base_xyz_solid;
pub mod bounded;
pub mod bounds;
pub mod d_x_d_y_d_z_solid;
pub mod d_x_d_yz_solid;
pub mod d_xy_d_z_solid;
pub mod d_xyz_solid;
pub mod distance_style;
pub mod geo_area;
pub mod geo_area_factory;
pub mod geo_area_shape;
pub mod geo_base_area_shape;
pub mod geo_base_bbox;
pub mod geo_base_bounds;
pub mod geo_base_circle;
pub mod geo_base_composite_area_shape;
pub mod geo_base_composite_membership_shape;
pub mod geo_base_composite_shape;
pub mod geo_base_distance_shape;
pub mod geo_base_membership_shape;
pub mod geo_base_path;
pub mod geo_base_polygon;
pub mod geo_base_shape;
pub mod geo_bbox;
pub mod geo_bbox_factory;
pub mod geo_bounds;
pub mod geo_circle;
pub mod geo_circle_factory;
pub mod geo_complex_polygon;
pub mod geo_composite_area_shape;
pub mod geo_composite_membership_shape;
pub mod geo_composite_polygon;
pub mod geo_concave_polygon;
pub mod geo_convex_polygon;
pub mod geo_degenerate_horizontal_line;
pub mod geo_degenerate_latitude_zone;
pub mod geo_degenerate_longitude_slice;
pub mod geo_degenerate_path;
pub mod geo_degenerate_point;
pub mod geo_degenerate_vertical_line;
pub mod geo_distance;
pub mod geo_distance_shape;
pub mod geo_exact_circle;
pub mod geo_latitude_zone;
pub mod geo_longitude_slice;
pub mod geo_membership_shape;
pub mod geo_north_latitude_zone;
pub mod geo_north_rectangle;
pub mod geo_outside_distance;
pub mod geo_path;
pub mod geo_path_factory;
pub mod geo_point;
pub mod geo_point_shape;
pub mod geo_point_shape_factory;
pub mod geo_polygon;
pub mod geo_polygon_factory;
pub mod geo_rectangle;
pub mod geo_s2_shape;
pub mod geo_s2_shape_factory;
pub mod geo_shape;
pub mod geo_sizeable;
pub mod geo_south_latitude_zone;
pub mod geo_south_rectangle;
pub mod geo_standard_circle;
pub mod geo_standard_path;
pub mod geo_wide_degenerate_horizontal_line;
pub mod geo_wide_longitude_slice;
pub mod geo_wide_north_rectangle;
pub mod geo_wide_rectangle;
pub mod geo_wide_south_rectangle;
pub mod geo_world;
pub mod lat_lon_bounds;
pub mod linear_distance;
pub mod linear_squared_distance;
pub mod membership;
pub mod normal_distance;
pub mod normal_squared_distance;
pub mod plane;
pub mod planet_model;
pub mod planet_object;
pub mod serializable_object;
pub mod sided_plane;
pub mod standard_objects;
pub mod standard_xyz_solid;
pub mod tools;
pub mod vector;
pub mod x_d_y_d_z_solid;
pub mod x_d_yz_solid;
pub mod xy_d_z_solid;
pub mod xyz_bounds;
pub mod xyz_solid;
pub mod xyz_solid_factory;
