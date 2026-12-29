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
use crate::spatial3d::geom::distance_style::DistanceStyle;
use crate::spatial3d::geom::geo_area_shape::GeoAreaShape;
use crate::spatial3d::geom::geo_distance::GeoDistance;

/// An area that supports geohashing, point membership and internal distance.
///
/// This API is experimental.
pub trait GeoDistanceShape: GeoAreaShape + GeoDistance {
  /// Updates `bounds` for the part of the shape within `distance_value`.
  ///
  /// The value must have been measured with `distance_style`. The bounds
  /// may enclose a larger region, but must include every point that remains
  /// after applying the distance limit.
  ///
  /// # Errors
  ///
  /// Propagates failures while computing or recording the bounds.
  fn get_distance_bounds<B: Bounds, D: DistanceStyle>(
    &self,
    bounds: &mut B,
    distance_style: &D,
    distance_value: f64,
  ) -> Result<()>;
}
