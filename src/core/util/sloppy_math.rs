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

/* some code derived from jodk: http://code.google.com/p/jodk/ (apache 2.0)
 * asin() derived from fdlibm: http://www.netlib.org/fdlibm/e_asin.c (public domain):
 * =============================================================================
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 *
 * Developed at SunSoft, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 * =============================================================================
 */

use crate::core::util::CoreHelper;
use std::sync::LazyLock;

/// Math functions that trade some accuracy for speed.
pub struct SloppyMath;

// Mean Earth radius in meters, from the WGS 84 reference.
// http://earth-info.nga.mil/GandG/publications/tr8350.2/wgs84fin.pdf
pub(crate) const TO_METERS: f64 = 6_371_008.771_4;

// The cosine and arcsine approximations share these reciprocal factorials.
const ONE_DIV_F2: f64 = 1.0 / 2.0;
const ONE_DIV_F3: f64 = 1.0 / 6.0;
const ONE_DIV_F4: f64 = 1.0 / 24.0;

// First 33 bits of π/2 (1.57079632673412561417e+00).
const PIO2_HI: f64 = f64::from_bits(0x3FF921FB54400000);
// Remainder π/2 - PIO2_HI (6.07710050650619224932e-11).
const PIO2_LO: f64 = f64::from_bits(0x3DD0B4611A626331);
const TWOPI_HI: f64 = 4.0 * PIO2_HI;
const TWOPI_LO: f64 = 4.0 * PIO2_LO;

const SIN_COS_TABS_SIZE: usize = (1 << 11) + 1;
const SIN_COS_DELTA_HI: f64 = TWOPI_HI / ((SIN_COS_TABS_SIZE - 1) as f64);
const SIN_COS_DELTA_LO: f64 = TWOPI_LO / ((SIN_COS_TABS_SIZE - 1) as f64);
const SIN_COS_INDEXER: f64 = 1.0 / (SIN_COS_DELTA_HI + SIN_COS_DELTA_LO);

// Largest absolute angle for fast table index reduction. Stay below
// i32::MAX / SIN_COS_INDEXER. A higher threshold covers more angles at
// the cost of accuracy. Using 99% of that upper bound gives worst-case
// errors around 1e-10, so leave additional headroom.
pub(crate) const SIN_COS_MAX_VALUE_FOR_INT_MODULO: f64 =
  (((i32::MAX >> 9) as f64) / SIN_COS_INDEXER) * 0.99;

// The fdlibm approximation is intended for values above 0.975
// (about sin(77.2°)), but works well down to at least sin(25°).
const ASIN_MAX_VALUE_FOR_TABS: f64 = 0.956_304_755_963_035_4;
const ASIN_TABS_SIZE: usize = (1 << 13) + 1;
const ASIN_DELTA: f64 = ASIN_MAX_VALUE_FOR_TABS / ((ASIN_TABS_SIZE - 1) as f64);
const ASIN_INDEXER: f64 = 1.0 / ASIN_DELTA;

// 1.57079632679489655800e+00
const ASIN_PIO2_HI: f64 = f64::from_bits(0x3FF921FB54442D18);
// 6.12323399573676603587e-17
const ASIN_PIO2_LO: f64 = f64::from_bits(0x3C91A62633145C07);
// 1.66666666666666657415e-01
const ASIN_PS0: f64 = f64::from_bits(0x3FC5555555555555);
// -3.25565818622400915405e-01
const ASIN_PS1: f64 = f64::from_bits(0xBFD4D61203EB6F7D);
// 2.01212532134862925881e-01
const ASIN_PS2: f64 = f64::from_bits(0x3FC9C1550E884455);
// -4.00555345006794114027e-02
const ASIN_PS3: f64 = f64::from_bits(0xBFA48228B5688F3B);
// 7.91534994289814532176e-04
const ASIN_PS4: f64 = f64::from_bits(0x3F49EFE07501B288);
// 3.47933107596021167570e-05
const ASIN_PS5: f64 = f64::from_bits(0x3F023DE10DFDF709);
// -2.40339491173441421878e+00
const ASIN_QS1: f64 = f64::from_bits(0xC0033A271C8A2D4B);
// 2.02094576023350569471e+00
const ASIN_QS2: f64 = f64::from_bits(0x40002AE59C598AC8);
// -6.88283971605453293030e-01
const ASIN_QS3: f64 = f64::from_bits(0xBFE6066C1B8D0159);
// 7.70381505559019352791e-02
const ASIN_QS4: f64 = f64::from_bits(0x3FB3B8C5B12E9282);

// Sample sine and cosine at angles from zero through 2π.
static SIN_COS_TABS: LazyLock<[[f64; SIN_COS_TABS_SIZE]; 2]> = LazyLock::new(|| {
  let mut cos_tab = [0.0; SIN_COS_TABS_SIZE];
  let sin_cos_pi_index = (SIN_COS_TABS_SIZE - 1) / 2;
  let sin_cos_pi_mul_0_5_index = sin_cos_pi_index / 2;
  let sin_cos_pi_mul_1_5_index = 3 * sin_cos_pi_index / 2;

  for (i, value) in cos_tab.iter_mut().enumerate() {
    let angle = (i as f64) * SIN_COS_DELTA_HI + (i as f64) * SIN_COS_DELTA_LO;
    let mut cos_angle = angle.cos();
    // Use exact zeros at odd multiples of π/2. Even tiny residuals here
    // hurt accuracy near a zero of cosine.
    if i == sin_cos_pi_mul_0_5_index || i == sin_cos_pi_mul_1_5_index {
      cos_angle = 0.0;
    }
    *value = cos_angle;
  }

  let mut sin_tab = [0.0; SIN_COS_TABS_SIZE];
  let sin_cos_pi_index = (SIN_COS_TABS_SIZE - 1) / 2;
  let sin_cos_pi_mul_2_index = 2 * sin_cos_pi_index;

  for (i, value) in sin_tab.iter_mut().enumerate() {
    let angle = (i as f64) * SIN_COS_DELTA_HI + (i as f64) * SIN_COS_DELTA_LO;
    let mut sin_angle = angle.sin();
    // Use exact zeros at π and 2π for the same reason.
    if i == sin_cos_pi_index || i == sin_cos_pi_mul_2_index {
      sin_angle = 0.0;
    }
    *value = sin_angle;
  }

  [cos_tab, sin_tab]
});

type AsinTables = (
  [f64; ASIN_TABS_SIZE],
  [f64; ASIN_TABS_SIZE],
  [f64; ASIN_TABS_SIZE],
  [f64; ASIN_TABS_SIZE],
  [f64; ASIN_TABS_SIZE],
);

static ASIN_TABS: LazyLock<AsinTables> = LazyLock::new(|| {
  let mut asin_tab = [0.0; ASIN_TABS_SIZE];
  let mut asin_der1_div_f1_tab = [0.0; ASIN_TABS_SIZE];
  let mut asin_der2_div_f2_tab = [0.0; ASIN_TABS_SIZE];
  let mut asin_der3_div_f3_tab = [0.0; ASIN_TABS_SIZE];
  let mut asin_der4_div_f4_tab = [0.0; ASIN_TABS_SIZE];

  for i in 0..ASIN_TABS_SIZE {
    // Sample x from zero through ASIN_MAX_VALUE_FOR_TABS.
    let x = (i as f64) * ASIN_DELTA;
    asin_tab[i] = x.asin();

    let one_minus_x_sq_inv = 1.0 / (1.0 - x * x);
    let one_minus_x_sq_inv0_5 = one_minus_x_sq_inv.sqrt();
    let one_minus_x_sq_inv1_5 = one_minus_x_sq_inv0_5 * one_minus_x_sq_inv;
    let one_minus_x_sq_inv2_5 = one_minus_x_sq_inv1_5 * one_minus_x_sq_inv;
    let one_minus_x_sq_inv3_5 = one_minus_x_sq_inv2_5 * one_minus_x_sq_inv;

    asin_der1_div_f1_tab[i] = one_minus_x_sq_inv0_5;
    asin_der2_div_f2_tab[i] = (x * one_minus_x_sq_inv1_5) * ONE_DIV_F2;
    asin_der3_div_f3_tab[i] = ((1.0 + 2.0 * x * x) * one_minus_x_sq_inv2_5) * ONE_DIV_F3;
    asin_der4_div_f4_tab[i] =
      ((5.0 + 2.0 * x * (2.0 + x * (5.0 - 2.0 * x))) * one_minus_x_sq_inv3_5) * ONE_DIV_F4;
  }

  (
    asin_tab,
    asin_der1_div_f1_tab,
    asin_der2_div_f2_tab,
    asin_der3_div_f3_tab,
    asin_der4_div_f4_tab,
  )
});

impl SloppyMath {
  /// Returns the haversine distance in meters between two points specified
  /// by latitude and longitude in decimal degrees. Handles points on opposite
  /// sides of the date line.
  ///
  /// The maximum error relative to the haversine distance is 40 cm. For
  /// distances below 1,000 km the typical error is about 0.01 mm.
  pub fn haversin_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    Self::haversin_meters_from_sort_key(Self::haversin_sort_key(lat1, lon1, lat2, lon2))
  }

  /// Converts a key from [`Self::haversin_sort_key`] into a distance in meters.
  pub fn haversin_meters_from_sort_key(sort_key: f64) -> f64 {
    let value = (sort_key * 0.5).sqrt();
    let value = CoreHelper::min_f64(1.0, value);
    TO_METERS * 2.0 * Self::asin(value)
  }

  /// Returns a key with the same ordering as [`Self::haversin_meters`] at
  /// lower cost. Use [`Self::haversin_meters_from_sort_key`] to complete the
  /// distance calculation when the actual distance is needed.
  pub fn haversin_sort_key(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let x1 = lat1.to_radians();
    let x2 = lat2.to_radians();
    let h1 = 1.0 - Self::cos(x1 - x2);
    let h2 = 1.0 - Self::cos((lon1 - lon2).to_radians());
    let h = h1 + Self::cos(x1) * Self::cos(x2) * h2;
    // Drop the three least significant bits so later rounding does not introduce ties.
    f64::from_bits(h.to_bits() & 0xFFFFFFFFFFFFFFF8)
  }

  /// Returns the cosine of angle `a` in radians, with error around `1e-15`.
  /// NaN and infinite angles yield NaN.
  pub fn cos(mut a: f64) -> f64 {
    if !a.is_finite() {
      return a.cos();
    }
    if a < 0.0 {
      a = -a;
    }
    if a > SIN_COS_MAX_VALUE_FOR_INT_MODULO {
      return a.cos();
    }

    // The nearest sample index can lie outside the table.
    let mut index = (a * SIN_COS_INDEXER + 0.5) as usize;
    let delta = (a - (index as f64) * SIN_COS_DELTA_HI) - (index as f64) * SIN_COS_DELTA_LO;
    // Wrap modulo SIN_COS_TABS_SIZE - 1. The last sample repeats the first.
    index &= SIN_COS_TABS_SIZE - 2;

    let [cos_tab, sin_tab] = &*SIN_COS_TABS;
    let index_cos = cos_tab[index];
    let index_sin = sin_tab[index];

    index_cos
      + delta
        * (-index_sin
          + delta
            * (-index_cos * ONE_DIV_F2
              + delta * (index_sin * ONE_DIV_F3 + delta * index_cos * ONE_DIV_F4)))
  }

  /// Returns the arc sine of `a` in radians between `-π/2` and `π/2`, with
  /// error around `1e-7`. NaN and values outside `[-1, 1]` yield NaN.
  pub fn asin(mut a: f64) -> f64 {
    // Use asin(-x) = -asin(x) to evaluate only the nonnegative half.
    // Use a lookup table away from one and the fdlibm approximation near one.
    let negate_result = if a < 0.0 {
      a = -a;
      true
    } else {
      false
    };

    if a <= ASIN_MAX_VALUE_FOR_TABS {
      let index = (a * ASIN_INDEXER + 0.5) as usize;
      let delta = a - (index as f64) * ASIN_DELTA;
      let (
        asin_tab,
        asin_der1_div_f1_tab,
        asin_der2_div_f2_tab,
        asin_der3_div_f3_tab,
        asin_der4_div_f4_tab,
      ) = &*ASIN_TABS;
      let result = asin_tab[index]
        + delta
          * (asin_der1_div_f1_tab[index]
            + delta
              * (asin_der2_div_f2_tab[index]
                + delta * (asin_der3_div_f3_tab[index] + delta * asin_der4_div_f4_tab[index])));
      if negate_result { -result } else { result }
    } else if a < 1.0 {
      // Near one, evaluate the fdlibm rational approximation at (1 - a) / 2.
      let t = (1.0 - a) * 0.5;
      let p = t
        * (ASIN_PS0
          + t * (ASIN_PS1 + t * (ASIN_PS2 + t * (ASIN_PS3 + t * (ASIN_PS4 + t * ASIN_PS5)))));
      let q = 1.0 + t * (ASIN_QS1 + t * (ASIN_QS2 + t * (ASIN_QS3 + t * ASIN_QS4)));
      let s = t.sqrt();
      let z = s + s * (p / q);
      let result = ASIN_PIO2_HI - ((z + z) - ASIN_PIO2_LO);
      if negate_result { -result } else { result }
    } else if a == 1.0 {
      if negate_result {
        -std::f64::consts::FRAC_PI_2
      } else {
        std::f64::consts::FRAC_PI_2
      }
    } else {
      // After handling both endpoints, only out-of-domain values and NaN remain.
      f64::NAN
    }
  }
}
