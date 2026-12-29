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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::{format_java_float, java_sin_cos};
use crate::spatial3d::geom::planet_model::PlanetModel;
use crate::spatial3d::geom::serializable_object::{SerializableObject, read_double, write_double};
use crate::spatial3d::geom::tools::Tools;
use crate::spatial3d::geom::vector::{Vector, VectorBase};
use std::f64::consts::PI;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};

/// A point on the surface of a sphere or ellipsoid.
///
/// The Cartesian coordinates determine equality and hashing. A point built
/// from angles retains those angles, including the chosen longitude at a pole.
/// A point built from coordinates alone computes the angles on first access.
///
/// This API is experimental.
#[derive(Debug)]
pub struct GeoPoint {
  vector: Vector,
  // Concurrent readers may compute the same value independently because each
  // calculation depends only on immutable coordinates. Publish each result
  // with one atomic store.
  // Negative infinity marks an unknown value in each of the three caches.
  /// Length of the vector from the planet's center.
  magnitude: AtomicU64,
  /// Angle above the equatorial plane, in radians.
  latitude: AtomicU64,
  /// Angle east of the prime meridian, in radians.
  longitude: AtomicU64,
}

impl Clone for GeoPoint {
  fn clone(&self) -> Self {
    Self {
      vector: self.vector,
      magnitude: AtomicU64::new(self.magnitude.load(Ordering::SeqCst)),
      latitude: AtomicU64::new(self.latitude.load(Ordering::SeqCst)),
      longitude: AtomicU64::new(self.longitude.load(Ordering::SeqCst)),
    }
  }
}

impl Deref for GeoPoint {
  type Target = Vector;

  fn deref(&self) -> &Vector {
    &self.vector
  }
}

impl AsRef<GeoPoint> for GeoPoint {
  fn as_ref(&self) -> &GeoPoint {
    self
  }
}

impl GeoPoint {
  /// Projects a direction onto the planet using precomputed sines and cosines.
  /// The supplied latitude and longitude are checked and retained in radians.
  /// The pairs `(sin_lat, cos_lat)` and `(sin_lon, cos_lon)` must describe
  /// the supplied angles. Their consistency is left to the caller.
  pub fn from_sin_cos_with_lat_lon(
    planet_model: &PlanetModel,
    sin_lat: f64,
    sin_lon: f64,
    cos_lat: f64,
    cos_lon: f64,
    lat: f64,
    lon: f64,
  ) -> Result<Self> {
    Self::from_magnitude_with_lat_lon(
      Vector::compute_desired_ellipsoid_magnitude(
        planet_model,
        cos_lat * cos_lon,
        cos_lat * sin_lon,
        sin_lat,
      ),
      cos_lat * cos_lon,
      cos_lat * sin_lon,
      sin_lat,
      lat,
      lon,
    )
  }

  /// Projects a direction onto the planet using only the sines and cosines
  /// of the latitude and longitude. The angles are recovered lazily.
  /// Supply `sin_lat` and `cos_lat` for latitude, `sin_lon` and `cos_lon` for longitude.
  pub fn from_sin_cos(
    planet_model: &PlanetModel,
    sin_lat: f64,
    sin_lon: f64,
    cos_lat: f64,
    cos_lon: f64,
  ) -> Self {
    Self::from_magnitude(
      Vector::compute_desired_ellipsoid_magnitude(
        planet_model,
        cos_lat * cos_lon,
        cos_lat * sin_lon,
        sin_lat,
      ),
      cos_lat * cos_lon,
      cos_lat * sin_lon,
      sin_lat,
    )
  }

  /// Constructs a point from latitude and longitude in radians.
  ///
  /// Latitude ranges from `-π/2` to `π/2` and longitude from `-π` to `π`.
  /// The direction is scaled to intersect the model's surface.
  pub fn new(planet_model: &PlanetModel, lat: f64, lon: f64) -> Result<Self> {
    // Share the angle reduction between sine and cosine for each coordinate.
    let (sin_lat, cos_lat) = java_sin_cos(lat);
    let (sin_lon, cos_lon) = java_sin_cos(lon);
    Self::from_sin_cos_with_lat_lon(planet_model, sin_lat, sin_lon, cos_lat, cos_lon, lat, lon)
  }

  /// Reads a point from a stream associated with a planet model. The stored
  /// coordinates already include the model's scaling.
  pub fn read_with_planet_model<R: Read + ?Sized>(
    _planet_model: &PlanetModel,
    input_stream: &mut R,
  ) -> Result<Self> {
    Self::read(input_stream)
  }

  /// Reads latitude, longitude, X, Y and Z in the order written by
  /// [`SerializableObject::write`].
  pub fn read<R: Read + ?Sized>(input_stream: &mut R) -> Result<Self> {
    // The wire format relies on left-to-right argument evaluation order.
    Ok(Self::from_lat_lon_xyz(
      read_double(input_stream)?,
      read_double(input_stream)?,
      read_double(input_stream)?,
      read_double(input_stream)?,
      read_double(input_stream)?,
    ))
  }

  /// Stores the five values from the stream without checking the angles or
  /// projecting the Cartesian coordinates onto the surface a second time.
  /// This also accepts externally supplied angles in radians and a point already
  /// on the target ellipsoid.
  pub fn from_lat_lon_xyz(lat: f64, lon: f64, x: f64, y: f64, z: f64) -> Self {
    Self {
      vector: Vector::new(x, y, z),
      magnitude: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
      latitude: AtomicU64::new(lat.to_bits()),
      longitude: AtomicU64::new(lon.to_bits()),
    }
  }

  /// Scales a unit vector onto the ellipsoid and stores latitude and longitude in radians.
  /// The latitude check precedes the longitude check when both are out of range.
  pub fn from_magnitude_with_lat_lon(
    magnitude: f64,
    x: f64,
    y: f64,
    z: f64,
    lat: f64,
    lon: f64,
  ) -> Result<Self> {
    let vector = Vector::new(x * magnitude, y * magnitude, z * magnitude);
    let magnitude = AtomicU64::new(magnitude.to_bits());
    // Comparisons with NaN are false in both directions.
    if lat > PI * 0.5 || lat < -PI * 0.5 {
      return Err(LuceneError::illegal_argument(format!(
        "Latitude {} is out of range: must range from -Math.PI/2 to Math.PI/2",
        format_java_float(lat)
      )));
    }
    if lon < -PI || lon > PI {
      return Err(LuceneError::illegal_argument(format!(
        "Longitude {} is out of range: must range from -Math.PI to Math.PI",
        format_java_float(lon)
      )));
    }
    Ok(Self {
      vector,
      magnitude,
      latitude: AtomicU64::new(lat.to_bits()),
      longitude: AtomicU64::new(lon.to_bits()),
    })
  }

  /// Scales a unit vector onto the ellipsoid by the given magnitude.
  pub fn from_magnitude(magnitude: f64, x: f64, y: f64, z: f64) -> Self {
    Self {
      vector: Vector::new(x * magnitude, y * magnitude, z * magnitude),
      magnitude: AtomicU64::new(magnitude.to_bits()),
      latitude: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
      longitude: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
    }
  }

  /// Constructs a point from Cartesian coordinates already on the desired ellipsoid.
  /// The length and both angles remain unknown until requested.
  pub fn from_xyz(x: f64, y: f64, z: f64) -> Self {
    Self {
      vector: Vector::new(x, y, z),
      magnitude: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
      latitude: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
      longitude: AtomicU64::new(f64::NEG_INFINITY.to_bits()),
    }
  }
}

impl SerializableObject for GeoPoint {
  /// Writes the angles before the coordinates, preserving a supplied polar longitude.
  fn write<W: Write + ?Sized>(&self, output_stream: &mut W) -> Result<()> {
    write_double(output_stream, self.get_latitude())?;
    write_double(output_stream, self.get_longitude())?;
    write_double(output_stream, self.x)?;
    write_double(output_stream, self.y)?;
    write_double(output_stream, self.z)
  }
}

impl GeoPoint {
  /// Angular distance in radians, independent of the planet model.
  /// Uses each vector's own magnitude. For distance along the ellipsoid,
  /// see [`PlanetModel::surface_distance`].
  pub fn arc_distance<V: VectorBase>(&self, v: &V) -> f64 {
    Tools::safe_acos(self.dot_product(v.vector()) / (self.magnitude() * v.magnitude()))
  }

  /// Returns the angle in radians to the position given by `(x, y, z)`.
  pub fn arc_distance_xyz(&self, x: f64, y: f64, z: f64) -> f64 {
    Tools::safe_acos(
      self.dot_product_xyz(x, y, z) / (self.magnitude() * Vector::magnitude_xyz(x, y, z)),
    )
  }

  /// Returns the latitude in radians, deriving it from Z and the magnitude if needed.
  pub fn get_latitude(&self) -> f64 {
    // Read the cached latitude just once.
    let mut lat = self.stored_latitude();
    if lat == f64::NEG_INFINITY {
      lat = libm::asin(self.z / self.magnitude());
      self.latitude.store(lat.to_bits(), Ordering::SeqCst);
    }
    lat
  }

  /// Returns the longitude in radians. When deriving it at a pole, both
  /// horizontal components are negligible and the longitude defaults to zero.
  pub fn get_longitude(&self) -> f64 {
    // Read the cached longitude just once.
    let mut lon = self.stored_longitude();
    if lon == f64::NEG_INFINITY {
      lon =
        if self.x.abs() < Vector::MINIMUM_RESOLUTION && self.y.abs() < Vector::MINIMUM_RESOLUTION {
          0.0
        } else {
          // A last-bit difference at antipodal longitudes changes the PI cutoff in LatLonBounds.
          libm::atan2(self.y, self.x)
        };
      self.longitude.store(lon.to_bits(), Ordering::SeqCst);
    }
    lon
  }

  // GeoDegeneratePoint uses the stored angles directly, including when they
  // came from a stream. These reads must not fill either lazy cache.
  pub(super) fn stored_latitude(&self) -> f64 {
    f64::from_bits(self.latitude.load(Ordering::SeqCst))
  }

  pub(super) fn stored_longitude(&self) -> f64 {
    f64::from_bits(self.longitude.load(Ordering::SeqCst))
  }
}

impl VectorBase for GeoPoint {
  fn vector(&self) -> &Vector {
    &self.vector
  }

  /// Reuses the supplied scale or computes the Cartesian length on first access.
  fn magnitude(&self) -> f64 {
    // Read the cached magnitude just once.
    let mut mag = f64::from_bits(self.magnitude.load(Ordering::SeqCst));
    if mag == f64::NEG_INFINITY {
      mag = self.vector.magnitude();
      self.magnitude.store(mag.to_bits(), Ordering::SeqCst);
    }
    mag
  }
}

impl GeoPoint {
  /// Compares the points within the resolution of each Cartesian component.
  pub fn is_identical(&self, p: &GeoPoint) -> bool {
    self.is_identical_xyz(p.x, p.y, p.z)
  }

  /// All three coordinate differences must be strictly below [`Vector::MINIMUM_RESOLUTION`].
  pub fn is_identical_xyz(&self, x: f64, y: f64, z: f64) -> bool {
    (self.x - x).abs() < Vector::MINIMUM_RESOLUTION
      && (self.y - y).abs() < Vector::MINIMUM_RESOLUTION
      && (self.z - z).abs() < Vector::MINIMUM_RESOLUTION
  }
}

impl PartialEq for GeoPoint {
  fn eq(&self, other: &Self) -> bool {
    self.vector == other.vector
  }
}

impl PartialEq<Vector> for GeoPoint {
  fn eq(&self, other: &Vector) -> bool {
    self.vector == *other
  }
}

impl PartialEq<GeoPoint> for Vector {
  fn eq(&self, other: &GeoPoint) -> bool {
    *self == other.vector
  }
}

impl Hash for GeoPoint {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.vector.hash(state)
  }
}

impl fmt::Display for GeoPoint {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    // Formatting a Cartesian point must not trigger a longitude calculation.
    if f64::from_bits(self.longitude.load(Ordering::SeqCst)) == f64::NEG_INFINITY {
      return fmt::Display::fmt(&self.vector, f);
    }
    write!(
      f,
      "[lat={}, lon={}({})]",
      format_java_float(self.get_latitude()),
      format_java_float(self.get_longitude()),
      self.vector
    )
  }
}
