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
use crate::spatial3d::geom::vector::Vector;

/// Implemented by 3D shapes that can determine whether a point is within them.
///
/// This API is experimental.
pub trait Membership {
  /// Returns `true` when `point` lies within the shape, using its Cartesian coordinates.
  fn is_within_vector(&self, point: &Vector) -> Result<bool> {
    self.is_within(point.x, point.y, point.z)
  }

  /// Returns `true` when `(x, y, z)` lies within the shape, without allocating a point.
  /// Returns `Ok(false)` for a point outside the shape and propagates geometry errors.
  fn is_within(&self, x: f64, y: f64, z: f64) -> Result<bool>;
}
