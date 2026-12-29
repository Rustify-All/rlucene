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
/// Shared operations for 3D geometry.
///
/// This API is experimental.
pub struct Tools;

impl Tools {
  /// Returns the arc cosine in radians. Rounding a normalized dot product can
  /// put it just outside `[-1, 1]`, so clamp it before computing the angle.
  /// A NaN passes through both comparisons unchanged.
  #[allow(clippy::manual_clamp)]
  pub fn safe_acos(mut value: f64) -> f64 {
    if value > 1.0 {
      value = 1.0;
    } else if value < -1.0 {
      value = -1.0;
    }
    libm::acos(value)
  }
}
