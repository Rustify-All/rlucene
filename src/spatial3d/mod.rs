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
//! Three-dimensional geometry and spatial search on ellipsoidal planet models.
//!
//! The [`geom`] module supplies the geometry underlying Lucene's spatial fields and queries.

/// Multi-valued Cartesian coordinates for distance sorting.
pub mod geo_3d_doc_values_field;
/// Indexed point fields and factories for queries over a planet surface.
pub mod geo_3d_point;
pub(crate) mod geo_3d_point_distance_comparator;
pub(crate) mod geo_3d_point_outside_distance_comparator;
/// Sort by distance to the outside of a shape.
pub mod geo_3d_point_outside_sort_field;
/// Sort by distance inside a circle or path.
pub mod geo_3d_point_sort_field;
pub(crate) mod geo_3d_util;

/// Cartesian vectors, points on a planet, their coordinate encodings and surface shapes.
pub mod geom;
/// Point queries that intersect an indexed field with a three-dimensional shape.
pub mod point_in_geo_3d_shape_query;
pub(crate) mod point_in_shape_intersect_visitor;
