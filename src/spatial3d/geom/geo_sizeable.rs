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
use crate::spatial3d::geom::geo_point::GeoPoint;

/// A shape that can be inscribed in a circle on the planet's surface.
///
/// This API is experimental.
pub trait GeoSizeable {
  /// The center is usually a [`GeoPoint`]. A degenerate point is its own
  /// center and can expose its coordinates through [`AsRef`].
  type Center: AsRef<GeoPoint>;

  /// Returns the angular radius of a circle enclosing the whole area.
  fn get_radius(&self) -> f64;

  /// Borrows the center of the enclosing circle used by [`Self::get_radius`].
  fn get_center(&self) -> &Self::Center;
}
