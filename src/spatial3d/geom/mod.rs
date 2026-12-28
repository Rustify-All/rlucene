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
//! Geometry for shapes on a sphere or ellipsoid, originally contributed as Geo3D.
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

pub mod bounded;
pub mod bounds;
pub mod geo_area;
pub mod geo_bounds;
pub mod geo_point;
pub mod geo_shape;
pub mod lat_lon_bounds;
pub mod membership;
pub mod plane;
pub mod planet_model;
pub mod planet_object;
pub mod serializable_object;
pub mod tools;
pub mod vector;
pub mod xyz_bounds;
