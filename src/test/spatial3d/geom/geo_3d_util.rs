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
use std::f64::consts::PI;

/// Angular conversions for spatial geometry tests.
pub(super) struct Geo3DUtil;

impl Geo3DUtil {
  /// How many radians are in one degree.
  pub(super) const RADIANS_PER_DEGREE: f64 = PI / 180.0;

  /// How many degrees are in one radian.
  #[allow(dead_code)]
  pub(super) const DEGREES_PER_RADIAN: f64 = 180.0 / PI;

  /// Converts degrees to radians.
  pub(super) fn from_degrees(degrees: f64) -> f64 {
    degrees * Self::RADIANS_PER_DEGREE
  }

  /// Converts radians to degrees.
  #[allow(dead_code)]
  pub(super) fn to_degrees(radians: f64) -> f64 {
    radians * Self::DEGREES_PER_RADIAN
  }
}
