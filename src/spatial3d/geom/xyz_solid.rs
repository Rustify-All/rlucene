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
use crate::spatial3d::geom::geo_area::GeoArea;
use crate::spatial3d::geom::planet_object::PlanetObject;
pub use crate::spatial3d::geom::standard_objects::XYZSolidEnum;

/// A rectangular solid clipped by lower and upper limits along the X, Y
/// and Z axes. Its intersection with the planet's surface defines the area.
///
/// This is an internal implementation detail of Geo3D.
pub trait XYZSolid: GeoArea + PlanetObject {}
