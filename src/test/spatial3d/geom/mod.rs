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
//! Tests for points, planes, bounding boxes, circles, paths, polygons, XYZ solids and binary serialization
//! on the sphere and ellipsoids. Random plane tests include nearly coincident points.
//! Angles are in radians. The Cartesian fixtures use the radii of the selected model.

mod geo_3d_util;
mod test_composite_geo_polygon_relationships;
mod test_geo_bbox;
mod test_geo_circle;
mod test_geo_convex_polygon;
mod test_geo_exact_circle;
mod test_geo_model;
mod test_geo_path;
mod test_geo_point;
mod test_geo_polygon;
mod test_plane;
mod test_random_binary_codec;
mod test_random_geo_polygon;
mod test_random_geo_shape_relationship;
mod test_random_plane;
mod test_simple_geo_polygon_relationships;
mod test_xyz_solid;
