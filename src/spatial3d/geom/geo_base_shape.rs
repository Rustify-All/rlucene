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
use crate::spatial3d::geom::geo_base_bounds::GeoBaseBounds;
use crate::spatial3d::geom::geo_shape::GeoShape;

/// A shape whose bounds account for the extrema of its planet model.
///
/// [`get_bounds`](super::geo_base_bounds::get_bounds) adds the axis extrema
/// inside the shape before the shape adds its own boundary contributions.
///
/// This is an internal implementation detail of Geo3D.
pub trait GeoBaseShape: GeoBaseBounds + GeoShape {}
