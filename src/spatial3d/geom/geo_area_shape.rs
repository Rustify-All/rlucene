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
use crate::spatial3d::geom::geo_area::GeoArea;
use crate::spatial3d::geom::geo_membership_shape::GeoMembershipShape;
use crate::spatial3d::geom::geo_shape::GeoShape;

/// An area that can determine how another shape relates to it.
///
/// This API is experimental.
pub trait GeoAreaShape: GeoMembershipShape + GeoArea {
  /// Tests whether `geo_shape` intersects any edge of this area.
  ///
  /// Returns `false` if this area contains `geo_shape` or the two are disjoint.
  /// If this area lies within `geo_shape` and testing its edges directly is
  /// difficult, an implementation may conservatively return `true`.
  ///
  /// # Errors
  ///
  /// Propagates errors from the bounds and intersection calculations.
  fn intersects_shape<S: GeoShape>(&self, geo_shape: &S) -> Result<bool>;
}
