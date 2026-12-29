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
use crate::spatial3d::geom::bounded::Bounded;
use crate::spatial3d::geom::membership::Membership;
use crate::spatial3d::geom::planet_object::PlanetObject;

/// A shape that uses its planet model and point membership to compute bounds.
///
/// For example, [`Bounded::get_bounds`] can use [`Membership::is_within_vector`]
/// to test the north pole of the model returned by [`PlanetObject::get_planet_model`].
/// If the shape includes the pole, it can drop the upper latitude and longitude
/// limits and add the pole itself to the Cartesian bounds.
///
/// This API is experimental.
pub trait GeoBounds: Bounded + Membership + PlanetObject {}
