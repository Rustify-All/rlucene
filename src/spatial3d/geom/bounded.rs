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
use crate::core::util::error::lucene_error::Result;
use crate::spatial3d::geom::bounds::Bounds;

/// A shape that can compute its bounds in the caller's coordinate system.
///
/// This API is experimental.
pub trait Bounded {
  /// Expands `bounds` in place to include this shape. The caller can pass the
  /// same accumulator to each component of a composite shape to bound them all.
  ///
  /// Use [`LatLonBounds`](super::lat_lon_bounds::LatLonBounds) for angular limits
  /// or [`XYZBounds`](super::xyz_bounds::XYZBounds) for Cartesian limits.
  ///
  /// # Errors
  ///
  /// Propagates errors from membership tests and boundary calculations.
  /// Contributions already made to `bounds` may remain on error.
  fn get_bounds<B: Bounds>(&self, bounds: &mut B) -> Result<()>;
}
