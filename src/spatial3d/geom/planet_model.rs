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
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::spatial3d::geom::geo_point::GeoPoint;
use crate::spatial3d::geom::serializable_object::{SerializableObject, read_double, write_double};
use crate::spatial3d::geom::vector::Vector;
use std::f64::consts::PI;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::sync::{Arc, LazyLock};

/// The unit sphere.
pub static SPHERE: LazyLock<Arc<PlanetModel>> = LazyLock::new(|| {
  Arc::new(expect_invariant!(
    PlanetModel::new(1.0, 1.0),
    "valid sphere"
  ))
});
// See http://earth-info.nga.mil/GandG/publications/tr8350.2/wgs84fin.pdf
/// The World Geodetic System 1984 (WGS 84) ellipsoid.
pub static WGS84: LazyLock<Arc<PlanetModel>> = LazyLock::new(|| {
  Arc::new(expect_invariant!(
    PlanetModel::new(6378137.0, 6356752.314245),
    "valid WGS84 ellipsoid"
  ))
});
// See https://georepository.com/ellipsoid_7008/Clarke-1866.html
/// The Clarke 1866 ellipsoid.
pub static CLARKE_1866: LazyLock<Arc<PlanetModel>> = LazyLock::new(|| {
  Arc::new(expect_invariant!(
    PlanetModel::new(6378206.4, 6356583.8),
    "valid Clarke 1866 ellipsoid"
  ))
});

/// Mathematical constants and surface calculations for a planet.
///
/// The equatorial axes share the same scale. In units of the mean radius, the surface satisfies
/// `(x² + y²) / xy_scaling² + z² / z_scaling² = 1`.
/// Surface distances are expressed as angles in radians.
///
/// This API is experimental.
#[derive(Clone, Debug)]
pub struct PlanetModel {
  /// Semi-major axis of the ellipsoid.
  pub a: f64,
  /// Semi-minor axis of the ellipsoid.
  pub b: f64,
  /// Scale factor for the X and Y axes.
  pub xy_scaling: f64,
  /// Scale factor for the Z axis.
  pub z_scaling: f64,
  /// Reciprocal of `xy_scaling`.
  pub inverse_xy_scaling: f64,
  /// Reciprocal of `z_scaling`.
  pub inverse_z_scaling: f64,
  /// Square of `inverse_xy_scaling`.
  pub inverse_xy_scaling_squared: f64,
  /// Square of `inverse_z_scaling`.
  pub inverse_z_scaling_squared: f64,
  /// Flattening of the scaled ellipsoid, `(xy_scaling - z_scaling) / xy_scaling`.
  pub scaled_flattening: f64,
  /// Ratio of the difference of the squared axes to the squared polar axis.
  pub square_ratio: f64,
  /// Mean radius `(2a + b) / 3`, as defined by H. Moritz in *Geodetic Reference System 1980*.
  /// See <ftp://athena.fsv.cvut.cz/ZFG/grs80-Moritz.pdf>.
  pub mean_radius: f64,
  /// Mean radius of the scaled ellipsoid.
  pub scale: f64,
  /// Reciprocal of `scale`.
  pub inverse_scale: f64,

  // Cache the poles, which are used frequently. Use scaled coordinates here,
  // since surface distances are expressed as angles.
  /// North pole.
  pub north_pole: GeoPoint,
  /// South pole.
  pub south_pole: GeoPoint,
  /// Point on the equator with the minimum X coordinate.
  pub min_x_pole: GeoPoint,
  /// Point on the equator with the maximum X coordinate.
  pub max_x_pole: GeoPoint,
  /// Point on the equator with the minimum Y coordinate.
  pub min_y_pole: GeoPoint,
  /// Point on the equator with the maximum Y coordinate.
  pub max_y_pole: GeoPoint,
  /// Minimum surface distance between opposite poles on the Z and X axes.
  pub minimum_pole_distance: f64,

  /// Maximum magnitude of a point on this planet's surface.
  pub max_value: f64,
  /// Number of integer buckets per unit of coordinate range.
  mul: f64,
  /// Width of a coordinate bucket used to decode a signed integer.
  pub decode: f64,
  /// Encoded value of the maximum coordinate.
  pub max_encoded_value: i32,
  /// Encoded value of the minimum coordinate.
  pub min_encoded_value: i32,
  /// Encoder for storing and retrieving 3D points as numeric doc values.
  pub doc_value_encoder: DocValueEncoder,
}

impl PlanetModel {
  /// Returns a shared reference to the [unit sphere](SPHERE).
  pub fn sphere() -> Arc<Self> {
    Arc::clone(&SPHERE)
  }

  /// Returns a shared reference to the [WGS 84 ellipsoid](WGS84).
  pub fn wgs84() -> Arc<Self> {
    Arc::clone(&WGS84)
  }

  /// Returns a shared reference to the [Clarke 1866 ellipsoid](CLARKE_1866).
  pub fn clarke_1866() -> Arc<Self> {
    Arc::clone(&CLARKE_1866)
  }

  /// Number of bits used to encode a single coordinate.
  const BITS: u32 = 32;

  /// Constructs an ellipsoid and normalizes its axes to the mean radius.
  ///
  /// `semi_major_axis` and `semi_minor_axis` are the lengths of the equatorial and polar
  /// radii, respectively, conventionally given in meters.
  ///
  /// # Errors
  ///
  /// Returns an error if a coordinate limit falls outside the model's encoding range.
  pub fn new(semi_major_axis: f64, semi_minor_axis: f64) -> Result<Self> {
    let a = semi_major_axis;
    let b = semi_minor_axis;
    let mean_radius = (2.0 * semi_major_axis + semi_minor_axis) / 3.0;
    let xy_scaling = semi_major_axis / mean_radius;
    let z_scaling = semi_minor_axis / mean_radius;
    let scale = (2.0 * xy_scaling + z_scaling) / 3.0;
    let inverse_xy_scaling = 1.0 / xy_scaling;
    let inverse_z_scaling = 1.0 / z_scaling;
    let scaled_flattening = (xy_scaling - z_scaling) * inverse_xy_scaling;
    let square_ratio = (xy_scaling * xy_scaling - z_scaling * z_scaling) / (z_scaling * z_scaling);
    let inverse_xy_scaling_squared = inverse_xy_scaling * inverse_xy_scaling;
    let inverse_z_scaling_squared = inverse_z_scaling * inverse_z_scaling;
    let north_pole =
      GeoPoint::from_magnitude_with_lat_lon(z_scaling, 0.0, 0.0, 1.0, PI * 0.5, 0.0)?;
    let south_pole =
      GeoPoint::from_magnitude_with_lat_lon(z_scaling, 0.0, 0.0, -1.0, -PI * 0.5, 0.0)?;
    let min_x_pole = GeoPoint::from_magnitude_with_lat_lon(xy_scaling, -1.0, 0.0, 0.0, 0.0, -PI)?;
    let max_x_pole = GeoPoint::from_magnitude_with_lat_lon(xy_scaling, 1.0, 0.0, 0.0, 0.0, 0.0)?;
    let min_y_pole =
      GeoPoint::from_magnitude_with_lat_lon(xy_scaling, 0.0, -1.0, 0.0, 0.0, -PI * 0.5)?;
    let max_y_pole =
      GeoPoint::from_magnitude_with_lat_lon(xy_scaling, 0.0, 1.0, 0.0, 0.0, PI * 0.5)?;

    let inverse_scale = 1.0 / scale;
    // The remaining fields depend on calculations that use the model itself.
    let mut model = Self {
      a,
      b,
      xy_scaling,
      z_scaling,
      inverse_xy_scaling,
      inverse_z_scaling,
      inverse_xy_scaling_squared,
      inverse_z_scaling_squared,
      scaled_flattening,
      square_ratio,
      mean_radius,
      scale,
      inverse_scale,
      north_pole,
      south_pole,
      min_x_pole,
      max_x_pole,
      min_y_pole,
      max_y_pole,
      minimum_pole_distance: 0.0,
      max_value: 0.0,
      mul: 0.0,
      decode: 0.0,
      max_encoded_value: 0,
      min_encoded_value: 0,
      doc_value_encoder: DocValueEncoder::UNINITIALIZED,
    };
    model.minimum_pole_distance = CoreHelper::min_f64(
      model.surface_distance(&model.north_pole, &model.south_pole),
      model.surface_distance(&model.min_x_pole, &model.max_x_pole),
    );
    model.max_value = model.get_maximum_magnitude();
    model.mul = (1i64 << Self::BITS) as f64 / (2.0 * model.max_value);
    model.decode = Self::get_next_safe_double(1.0 / model.mul);
    model.min_encoded_value = model.encode_value(-model.max_value)?;
    model.max_encoded_value = model.encode_value(model.max_value)?;
    model.doc_value_encoder = DocValueEncoder::new(&model);
    Ok(model)
  }

  /// Reads the semi-major and semi-minor axes from `input_stream` and reconstructs the model.
  ///
  /// # Errors
  ///
  /// Returns an error if reading the axes or constructing the model fails.
  pub fn read<R: Read + ?Sized>(input_stream: &mut R) -> Result<Self> {
    Self::new(read_double(input_stream)?, read_double(input_stream)?)
  }
}

impl SerializableObject for PlanetModel {
  /// Writes the semi-major axis followed by the semi-minor axis.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.a)?;
    write_double(output_stream, self.b)
  }
}

impl PlanetModel {
  /// Returns whether the equatorial and polar scale factors are equal.
  pub fn is_sphere(&self) -> bool {
    self.xy_scaling == self.z_scaling
  }

  /// Returns the smallest magnitude of any point on the ellipsoid.
  pub fn get_minimum_magnitude(&self) -> f64 {
    CoreHelper::min_f64(self.xy_scaling, self.z_scaling)
  }

  /// Returns the largest magnitude of any point on the ellipsoid.
  pub fn get_maximum_magnitude(&self) -> f64 {
    CoreHelper::max_f64(self.xy_scaling, self.z_scaling)
  }

  /// Returns the minimum X coordinate on the ellipsoid.
  pub fn get_minimum_x_value(&self) -> f64 {
    -self.xy_scaling
  }
  /// Returns the maximum X coordinate on the ellipsoid.
  pub fn get_maximum_x_value(&self) -> f64 {
    self.xy_scaling
  }
  /// Returns the minimum Y coordinate on the ellipsoid.
  pub fn get_minimum_y_value(&self) -> f64 {
    -self.xy_scaling
  }
  /// Returns the maximum Y coordinate on the ellipsoid.
  pub fn get_maximum_y_value(&self) -> f64 {
    self.xy_scaling
  }
  /// Returns the minimum Z coordinate on the ellipsoid.
  pub fn get_minimum_z_value(&self) -> f64 {
    -self.z_scaling
  }
  /// Returns the maximum Z coordinate on the ellipsoid.
  pub fn get_maximum_z_value(&self) -> f64 {
    self.z_scaling
  }
  /// Returns the mean radius in the units supplied for the two axes.
  pub fn get_mean_radius(&self) -> f64 {
    self.mean_radius
  }

  /// Quantizes a coordinate to a signed 32-bit integer, rounding down.
  ///
  /// # Errors
  ///
  /// Returns an error if `x` is outside the range `[-max_value, max_value]`.
  pub fn encode_value(&self, mut x: f64) -> Result<i32> {
    if x > self.get_maximum_magnitude() {
      return Err(LuceneError::illegal_argument(format!(
        "value={} is out-of-bounds (greater than planetMax={})",
        format_java_float(x),
        format_java_float(self.get_maximum_magnitude())
      )));
    }
    if x == self.get_maximum_magnitude() {
      // Keep the upper endpoint in the last signed integer bucket.
      x = x.next_down();
    }
    if x < -self.get_maximum_magnitude() {
      return Err(LuceneError::illegal_argument(format!(
        "value={} is out-of-bounds (less than than -planetMax={})",
        format_java_float(x),
        format_java_float(-self.get_maximum_magnitude())
      )));
    }
    let result = (x / self.decode).floor() as i64;
    debug_assert!(result >= i64::from(i32::MIN));
    debug_assert!(result <= i64::from(i32::MAX));
    Ok(result as i32)
  }

  /// Decodes a signed 32-bit integer to a coordinate in this planet's range.
  pub fn decode_value(&self, x: i32) -> f64 {
    let result = if x == self.min_encoded_value {
      // The minimum need not lie on a bucket boundary. Return the endpoint itself
      // so the decoded value stays within the range of the planet.
      -self.max_value
    } else if x == self.max_encoded_value {
      self.max_value
    } else {
      // Decoding to the center of the bucket keeps the encoding stable.
      (f64::from(x) + 0.5) * self.decode
    };
    debug_assert!(result >= -self.max_value && result <= self.max_value);
    result
  }

  /// Returns the encoder for this planet's 3D point doc values.
  pub fn get_doc_value_encoder(&self) -> &DocValueEncoder {
    &self.doc_value_encoder
  }

  /// Returns a value at least as large as `x` that remains unchanged when multiplied
  /// and then divided by the same nonzero 32-bit integer.
  fn get_next_safe_double(x: f64) -> f64 {
    // Work with the bits of the floating-point value.
    let mut bits = BitUtil::double_to_long_bits(x);
    // Round upward before clearing the low bits of the significand.
    bits = bits.wrapping_add(i64::from(i32::MAX));
    bits &= !i64::from(i32::MAX);
    // Convert the rounded bit pattern back to a coordinate interval.
    let result = f64::from_bits(bits as u64);
    debug_assert!(result >= x);
    result
  }

  /// Returns whether `v` lies on the surface of the planet within the resolution limit.
  pub fn point_on_surface(&self, v: &Vector) -> bool {
    self.point_on_surface_xyz(v.x, v.y, v.z)
  }

  /// Returns whether `(x, y, z)` lies on the planet's surface within the resolution limit.
  pub fn point_on_surface_xyz(&self, x: f64, y: f64, z: f64) -> bool {
    // The surface satisfies (x² + y²) / xy_scaling² + z² / z_scaling² - 1 = 0.
    (x * x * self.inverse_xy_scaling * self.inverse_xy_scaling
      + y * y * self.inverse_xy_scaling * self.inverse_xy_scaling
      + z * z * self.inverse_z_scaling * self.inverse_z_scaling
      - 1.0)
      .abs()
      < Vector::MINIMUM_RESOLUTION
  }

  /// Returns whether `v` lies outside the planet's surface beyond the resolution limit.
  pub fn point_outside(&self, v: &Vector) -> bool {
    self.point_outside_xyz(v.x, v.y, v.z)
  }

  /// Returns whether `(x, y, z)` lies outside the planet's surface beyond the resolution limit.
  pub fn point_outside_xyz(&self, x: f64, y: f64, z: f64) -> bool {
    // Outside the surface, (x² + y²) / xy_scaling² + z² / z_scaling² exceeds 1.
    (x * x + y * y) * self.inverse_xy_scaling * self.inverse_xy_scaling
      + z * z * self.inverse_z_scaling * self.inverse_z_scaling
      - 1.0
      > Vector::MINIMUM_RESOLUTION
  }

  /// Scales `vector` along its direction until it reaches the planet's surface.
  pub fn create_surface_point(&self, vector: &Vector) -> GeoPoint {
    self.create_surface_point_xyz(vector.x, vector.y, vector.z)
  }

  /// Scales `(x, y, z)` along the ray from the origin to the planet's surface.
  pub fn create_surface_point_xyz(&self, x: f64, y: f64, z: f64) -> GeoPoint {
    // Substitute (tx, ty, tz) into the surface equation and solve for t.
    // t² ((x² + y²) / xy_scaling² + z² / z_scaling²) = 1.
    // Take the positive root t = sqrt(1 / ((x² + y²) / xy_scaling² + z² / z_scaling²)).
    let t = (1.0
      / (x * x * self.inverse_xy_scaling_squared
        + y * y * self.inverse_xy_scaling_squared
        + z * z * self.inverse_z_scaling_squared))
      .sqrt();
    GeoPoint::from_xyz(t * x, t * y, t * z)
  }

  /// Projects the midpoint of `pt1` and `pt2` onto the planet's surface.
  ///
  /// Returns `None` if the midpoint is too close to the origin to define a unique direction.
  pub fn bisection(&self, pt1: &GeoPoint, pt2: &GeoPoint) -> Option<GeoPoint> {
    let a0 = (pt1.x + pt2.x) * 0.5;
    let b0 = (pt1.y + pt2.y) * 0.5;
    let c0 = (pt1.z + pt2.z) * 0.5;
    let denom = self.inverse_xy_scaling_squared * a0 * a0
      + self.inverse_xy_scaling_squared * b0 * b0
      + self.inverse_z_scaling_squared * c0 * c0;
    if denom < Vector::MINIMUM_RESOLUTION {
      // Bisection is undefined.
      return None;
    }
    let t = (1.0 / denom).sqrt();
    Some(GeoPoint::from_xyz(t * a0, t * b0, t * c0))
  }

  /// Computes the surface distance between `pt1` and `pt2` as an adjusted angle in radians.
  ///
  /// Multiply the angle by the mean radius to obtain a distance in the units of the axes.
  /// On a sphere the angle is the arc distance given by [`GeoPoint::arc_distance`].
  pub fn surface_distance(&self, pt1: &GeoPoint, pt2: &GeoPoint) -> f64 {
    let l = pt2.get_longitude() - pt1.get_longitude();
    let u1 = libm::atan((1.0 - self.scaled_flattening) * pxfm::f_tan(pt1.get_latitude()));
    let u2 = libm::atan((1.0 - self.scaled_flattening) * pxfm::f_tan(pt2.get_latitude()));
    // Near antipodes, the iteration can amplify a one-ulp difference in sin(U1).
    let sin_u1 = pxfm::f_sin(u1);
    let cos_u1 = pxfm::f_cos(u1);
    let sin_u2 = pxfm::f_sin(u2);
    let cos_u2 = pxfm::f_cos(u2);
    let d_cos_u1_cos_u2 = cos_u1 * cos_u2;
    let d_cos_u1_sin_u2 = cos_u1 * sin_u2;
    let d_sin_u1_sin_u2 = sin_u1 * sin_u2;
    let d_sin_u1_cos_u2 = sin_u1 * cos_u2;

    let mut lambda = l;
    let mut iter_limit = 0;
    let mut cos_sq_alpha;
    let mut sin_sigma;
    let mut cos2_sigma_m;
    let mut cos_sigma;
    let mut sigma;
    // Iterate the longitude difference on the auxiliary sphere.
    loop {
      let sin_lambda = pxfm::f_sin(lambda);
      let cos_lambda = pxfm::f_cos(lambda);
      sin_sigma = ((cos_u2 * sin_lambda) * (cos_u2 * sin_lambda)
        + (d_cos_u1_sin_u2 - d_sin_u1_cos_u2 * cos_lambda)
          * (d_cos_u1_sin_u2 - d_sin_u1_cos_u2 * cos_lambda))
        .sqrt();
      if sin_sigma == 0.0 {
        return 0.0;
      }
      cos_sigma = d_sin_u1_sin_u2 + d_cos_u1_cos_u2 * cos_lambda;
      sigma = libm::atan2(sin_sigma, cos_sigma);
      let sin_alpha = d_cos_u1_cos_u2 * sin_lambda / sin_sigma;
      cos_sq_alpha = 1.0 - sin_alpha * sin_alpha;
      cos2_sigma_m = cos_sigma - 2.0 * d_sin_u1_sin_u2 / cos_sq_alpha;
      if cos2_sigma_m.is_nan() {
        cos2_sigma_m = 0.0; // Equatorial line with cosSqAlpha=0.
      }
      let c = self.scaled_flattening / 16.0
        * cos_sq_alpha
        * (4.0 + self.scaled_flattening * (4.0 - 3.0 * cos_sq_alpha));
      let lambda_p = lambda;
      lambda = l
        + (1.0 - c)
          * self.scaled_flattening
          * sin_alpha
          * (sigma
            + c
              * sin_sigma
              * (cos2_sigma_m + c * cos_sigma * (-1.0 + 2.0 * cos2_sigma_m * cos2_sigma_m)));
      if (lambda - lambda_p).abs() >= Vector::MINIMUM_RESOLUTION {
        iter_limit += 1;
        if iter_limit < 100 {
          continue;
        }
      }
      break;
    }
    let u_sq = cos_sq_alpha * self.square_ratio;
    let a = 1.0 + u_sq / 16384.0 * (4096.0 + u_sq * (-768.0 + u_sq * (320.0 - 175.0 * u_sq)));
    let b = u_sq / 1024.0 * (256.0 + u_sq * (-128.0 + u_sq * (74.0 - 47.0 * u_sq)));
    let delta_sigma = b
      * sin_sigma
      * (cos2_sigma_m
        + b / 4.0
          * (cos_sigma * (-1.0 + 2.0 * cos2_sigma_m * cos2_sigma_m)
            - b / 6.0
              * cos2_sigma_m
              * (-3.0 + 4.0 * sin_sigma * sin_sigma)
              * (-3.0 + 4.0 * cos2_sigma_m * cos2_sigma_m)));
    self.z_scaling * self.inverse_scale * a * (sigma - delta_sigma)
  }

  /// Projects the starting point `from` along the given initial bearing for distance `dist`.
  ///
  /// `dist` is the adjusted angle returned by [`Self::surface_distance`]. The bearing is
  /// measured clockwise in radians from north, with `π/2` pointing east at the equator.
  /// A bearing of π points south and 3π/2 points west. A full turn returns to north.
  ///
  /// # Errors
  ///
  /// Returns an error if the resulting latitude or longitude is out of range.
  pub fn surface_point_on_bearing(
    &self,
    from: &GeoPoint,
    dist: f64,
    bearing: f64,
  ) -> Result<GeoPoint> {
    // Vincenty's direct formula accounts for the flattening of the ellipsoid.
    // See https://en.wikipedia.org/wiki/Vincenty%27s_formulae
    // Adapted from http://www.movable-type.co.uk/scripts/latlong-vincenty.html
    let lat = from.get_latitude();
    let lon = from.get_longitude();
    let sin_alpha1 = pxfm::f_sin(bearing);
    let cos_alpha1 = pxfm::f_cos(bearing);
    let tan_u1 = (1.0 - self.scaled_flattening) * pxfm::f_tan(lat);
    let cos_u1 = 1.0 / (1.0 + tan_u1 * tan_u1).sqrt();
    let sin_u1 = tan_u1 * cos_u1;

    let sigma1 = libm::atan2(tan_u1, cos_alpha1);
    let sin_alpha = cos_u1 * sin_alpha1;
    let cos_sq_alpha = 1.0 - sin_alpha * sin_alpha;
    let u_sq = cos_sq_alpha * self.square_ratio;
    let a = 1.0 + u_sq / 16384.0 * (4096.0 + u_sq * (-768.0 + u_sq * (320.0 - 175.0 * u_sq)));
    let b = u_sq / 1024.0 * (256.0 + u_sq * (-128.0 + u_sq * (74.0 - 47.0 * u_sq)));

    let mut cos2_sigma_m;
    let mut sin_sigma;
    let mut cos_sigma;
    let mut sigma = dist / (self.z_scaling * self.inverse_scale * a);
    let mut iterations = 0;
    // Refine the angular distance on the auxiliary sphere.
    loop {
      cos2_sigma_m = pxfm::f_cos(2.0 * sigma1 + sigma);
      sin_sigma = pxfm::f_sin(sigma);
      cos_sigma = pxfm::f_cos(sigma);
      let delta_sigma = b
        * sin_sigma
        * (cos2_sigma_m
          + b / 4.0
            * (cos_sigma * (-1.0 + 2.0 * cos2_sigma_m * cos2_sigma_m)
              - b / 6.0
                * cos2_sigma_m
                * (-3.0 + 4.0 * sin_sigma * sin_sigma)
                * (-3.0 + 4.0 * cos2_sigma_m * cos2_sigma_m)));
      let sigma_prime = sigma;
      sigma = dist / (self.z_scaling * self.inverse_scale * a) + delta_sigma;
      if (sigma - sigma_prime).abs() >= Vector::MINIMUM_RESOLUTION {
        iterations += 1;
        if iterations < 100 {
          continue;
        }
      }
      break;
    }
    let x = sin_u1 * sin_sigma - cos_u1 * cos_sigma * cos_alpha1;
    let phi2 = libm::atan2(
      sin_u1 * cos_sigma + cos_u1 * sin_sigma * cos_alpha1,
      (1.0 - self.scaled_flattening) * (sin_alpha * sin_alpha + x * x).sqrt(),
    );
    let lambda = libm::atan2(
      sin_sigma * sin_alpha1,
      cos_u1 * cos_sigma - sin_u1 * sin_sigma * cos_alpha1,
    );
    let c = self.scaled_flattening / 16.0
      * cos_sq_alpha
      * (4.0 + self.scaled_flattening * (4.0 - 3.0 * cos_sq_alpha));
    let l = lambda
      - (1.0 - c)
        * self.scaled_flattening
        * sin_alpha
        * (sigma
          + c
            * sin_sigma
            * (cos2_sigma_m + c * cos_sigma * (-1.0 + 2.0 * cos2_sigma_m * cos2_sigma_m)));
    // Normalize the longitude to the interval from -π to π.
    let lambda2 = (lon + l + 3.0 * PI) % (2.0 * PI) - PI;
    GeoPoint::new(self, phi2, lambda2)
  }
}

/// Encodes and decodes a 3D point as a sortable 63-bit numeric doc value.
///
/// Each coordinate occupies 21 bits, with X in the high bits and Z in the low bits.
#[derive(Clone, Copy, Debug)]
pub struct DocValueEncoder {
  // Keep a copy of the model bounds so the encoder can be stored in the model.
  /// Lower bound of the X coordinate.
  minimum_x_value: f64,
  /// Upper bound of the X coordinate.
  maximum_x_value: f64,
  /// Lower bound of the Y coordinate.
  minimum_y_value: f64,
  /// Upper bound of the Y coordinate.
  maximum_y_value: f64,
  /// Lower bound of the Z coordinate.
  minimum_z_value: f64,
  /// Upper bound of the Z coordinate.
  maximum_z_value: f64,
  /// X coordinate interval between consecutive encoded values.
  inverse_x_factor: f64,
  /// Y coordinate interval between consecutive encoded values.
  inverse_y_factor: f64,
  /// Z coordinate interval between consecutive encoded values.
  inverse_z_factor: f64,
  /// Multiplier that maps the X range to 21 bits.
  x_factor: f64,
  /// Multiplier that maps the Y range to 21 bits.
  y_factor: f64,
  /// Multiplier that maps the Z range to 21 bits.
  z_factor: f64,
  /// Adjustment applied to X bounds to allow for quantization error.
  x_step: f64,
  /// Adjustment applied to Y bounds to allow for quantization error.
  y_step: f64,
  /// Adjustment applied to Z bounds to allow for quantization error.
  z_step: f64,
}

impl DocValueEncoder {
  /// Placeholder used until the planet model's coordinate limits are available.
  const UNINITIALIZED: Self = Self {
    minimum_x_value: 0.0,
    maximum_x_value: 0.0,
    minimum_y_value: 0.0,
    maximum_y_value: 0.0,
    minimum_z_value: 0.0,
    maximum_z_value: 0.0,
    inverse_x_factor: 0.0,
    inverse_y_factor: 0.0,
    inverse_z_factor: 0.0,
    x_factor: 0.0,
    y_factor: 0.0,
    z_factor: 0.0,
    x_step: 0.0,
    y_step: 0.0,
    z_step: 0.0,
  };

  // The encoding is floor((value - minimum) * factor + 0.5).
  // The maximum must map to 0x1FFFFF, so (maximum - minimum) * factor = 0x1FFFFF.
  // This gives factor = 0x1FFFFF / (maximum - minimum).
  /// Reciprocal of the largest unsigned 21-bit value.
  const INVERSE_MAXIMUM_VALUE: f64 = 1.0 / 0x1FFFFF as f64;

  // Quantization can make a bounding box too small. A single interval is insufficient,
  // so expand each bound by ten intervals (LUCENE-7430).
  /// Number of quantization intervals by which to expand each bound.
  const STEP_FUDGE: f64 = 10.0;

  /// Computes each axis's encoding factor, decoding interval, and bound adjustment.
  fn new(planet_model: &PlanetModel) -> Self {
    let maximum_x_value = planet_model.get_maximum_x_value();
    let minimum_x_value = planet_model.get_minimum_x_value();
    let inverse_x_factor = (maximum_x_value - minimum_x_value) * Self::INVERSE_MAXIMUM_VALUE;
    let maximum_y_value = planet_model.get_maximum_y_value();
    let minimum_y_value = planet_model.get_minimum_y_value();
    let inverse_y_factor = (maximum_y_value - minimum_y_value) * Self::INVERSE_MAXIMUM_VALUE;
    let maximum_z_value = planet_model.get_maximum_z_value();
    let minimum_z_value = planet_model.get_minimum_z_value();
    let inverse_z_factor = (maximum_z_value - minimum_z_value) * Self::INVERSE_MAXIMUM_VALUE;
    let x_factor = 1.0 / inverse_x_factor;
    let y_factor = 1.0 / inverse_y_factor;
    let z_factor = 1.0 / inverse_z_factor;
    let x_step = inverse_x_factor * Self::STEP_FUDGE;
    let y_step = inverse_y_factor * Self::STEP_FUDGE;
    let z_step = inverse_z_factor * Self::STEP_FUDGE;
    Self {
      minimum_x_value,
      maximum_x_value,
      minimum_y_value,
      maximum_y_value,
      minimum_z_value,
      maximum_z_value,
      inverse_x_factor,
      inverse_y_factor,
      inverse_z_factor,
      x_factor,
      y_factor,
      z_factor,
      x_step,
      y_step,
      z_step,
    }
  }

  /// Encodes `point` as a single numeric doc value.
  ///
  /// # Errors
  ///
  /// Returns an error if any coordinate is outside the corresponding axis bounds.
  pub fn encode_point(&self, point: &GeoPoint) -> Result<i64> {
    self.encode_point_xyz(point.x, point.y, point.z)
  }

  /// Packs the quantized X, Y, and Z coordinates into one numeric doc value.
  ///
  /// # Errors
  ///
  /// Returns an error if any coordinate is outside the corresponding axis bounds.
  pub fn encode_point_xyz(&self, x: f64, y: f64, z: f64) -> Result<i64> {
    let x_encoded = self.encode_x(x)?;
    let y_encoded = self.encode_y(y)?;
    let z_encoded = self.encode_z(z)?;
    Ok(
      (i64::from(x_encoded & 0x1FFFFF) << 42)
        | (i64::from(y_encoded & 0x1FFFFF) << 21)
        | i64::from(z_encoded & 0x1FFFFF),
    )
  }

  /// Decodes a numeric doc value into a [`GeoPoint`].
  pub fn decode_point(&self, doc_value: i64) -> GeoPoint {
    GeoPoint::from_xyz(
      self.decode_x((doc_value >> 42) as i32 & 0x1FFFFF),
      self.decode_y((doc_value >> 21) as i32 & 0x1FFFFF),
      self.decode_z(doc_value as i32 & 0x1FFFFF),
    )
  }

  /// Decodes the X coordinate of a numeric doc value.
  pub fn decode_x_value(&self, doc_value: i64) -> f64 {
    self.decode_x((doc_value >> 42) as i32 & 0x1FFFFF)
  }

  /// Decodes the Y coordinate of a numeric doc value.
  pub fn decode_y_value(&self, doc_value: i64) -> f64 {
    self.decode_y((doc_value >> 21) as i32 & 0x1FFFFF)
  }

  /// Decodes the Z coordinate of a numeric doc value.
  pub fn decode_z_value(&self, doc_value: i64) -> f64 {
    self.decode_z(doc_value as i32 & 0x1FFFFF)
  }

  /// Lowers the X bound by one adjusted quantization step.
  pub fn round_down_x(&self, start_value: f64) -> f64 {
    start_value - self.x_step
  }

  /// Raises the X bound by one adjusted quantization step.
  pub fn round_up_x(&self, start_value: f64) -> f64 {
    start_value + self.x_step
  }

  /// Lowers the Y bound by one adjusted quantization step.
  pub fn round_down_y(&self, start_value: f64) -> f64 {
    start_value - self.y_step
  }

  /// Raises the Y bound by one adjusted quantization step.
  pub fn round_up_y(&self, start_value: f64) -> f64 {
    start_value + self.y_step
  }

  /// Lowers the Z bound by one adjusted quantization step.
  pub fn round_down_z(&self, start_value: f64) -> f64 {
    start_value - self.z_step
  }

  /// Raises the Z bound by one adjusted quantization step.
  pub fn round_up_z(&self, start_value: f64) -> f64 {
    start_value + self.z_step
  }

  // Both endpoints must fit in 21 bits and decode to the original limits of the model.
  // Center each endpoint in its rounding interval so that a small displacement from
  // that endpoint still decodes to the same value.
  /// Quantizes an X coordinate to the nearest 21-bit value.
  fn encode_x(&self, x: f64) -> Result<i32> {
    if x > self.maximum_x_value {
      return Err(LuceneError::illegal_argument(
        "x value exceeds planet model maximum",
      ));
    } else if x < self.minimum_x_value {
      return Err(LuceneError::illegal_argument(
        "x value less than planet model minimum",
      ));
    }
    Ok(((x - self.minimum_x_value) * self.x_factor + 0.5).floor() as i32)
  }

  /// Converts a 21-bit value back to an X coordinate.
  fn decode_x(&self, x: i32) -> f64 {
    f64::from(x) * self.inverse_x_factor + self.minimum_x_value
  }

  /// Quantizes a Y coordinate to the nearest 21-bit value.
  fn encode_y(&self, y: f64) -> Result<i32> {
    if y > self.maximum_y_value {
      return Err(LuceneError::illegal_argument(
        "y value exceeds planet model maximum",
      ));
    } else if y < self.minimum_y_value {
      return Err(LuceneError::illegal_argument(
        "y value less than planet model minimum",
      ));
    }
    Ok(((y - self.minimum_y_value) * self.y_factor + 0.5).floor() as i32)
  }

  /// Converts a 21-bit value back to a Y coordinate.
  fn decode_y(&self, y: i32) -> f64 {
    f64::from(y) * self.inverse_y_factor + self.minimum_y_value
  }

  /// Quantizes a Z coordinate to the nearest 21-bit value.
  fn encode_z(&self, z: f64) -> Result<i32> {
    if z > self.maximum_z_value {
      return Err(LuceneError::illegal_argument(
        "z value exceeds planet model maximum",
      ));
    } else if z < self.minimum_z_value {
      return Err(LuceneError::illegal_argument(
        "z value less than planet model minimum",
      ));
    }
    Ok(((z - self.minimum_z_value) * self.z_factor + 0.5).floor() as i32)
  }

  /// Converts a 21-bit value back to a Z coordinate.
  fn decode_z(&self, z: i32) -> f64 {
    f64::from(z) * self.inverse_z_factor + self.minimum_z_value
  }
}

impl PartialEq for PlanetModel {
  /// Compares the lengths of the two original axes.
  fn eq(&self, other: &Self) -> bool {
    self.a == other.a && self.b == other.b
  }
}

impl PlanetModel {
  /// Returns the wrapping sum of the 32-bit hash codes of the two axes.
  pub fn hash_code(&self) -> i32 {
    let a = BitUtil::double_to_long_bits(self.a) as u64;
    let b = BitUtil::double_to_long_bits(self.b) as u64;
    ((a ^ (a >> 32)) as i32).wrapping_add((b ^ (b >> 32)) as i32)
  }
}

impl Hash for PlanetModel {
  /// Hashes equal axis lengths identically, including positive and negative zero.
  fn hash<H: Hasher>(&self, state: &mut H) {
    CoreHelper::hash_bits_f64_for_primitive_eq(self.a).hash(state);
    CoreHelper::hash_bits_f64_for_primitive_eq(self.b).hash(state);
  }
}

impl fmt::Display for PlanetModel {
  /// Formats a named ellipsoid by name and other models by their two axes.
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if self == SPHERE.as_ref() {
      f.write_str("PlanetModel.SPHERE")
    } else if self == WGS84.as_ref() {
      f.write_str("PlanetModel.WGS84")
    } else if self == CLARKE_1866.as_ref() {
      f.write_str("PlanetModel.CLARKE_1866")
    } else {
      write!(
        f,
        "PlanetModel(xyScaling={} zScaling={})",
        format_java_float(self.a),
        format_java_float(self.b)
      )
    }
  }
}
