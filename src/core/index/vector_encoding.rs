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
#[cfg(test)]
use rand::{Rng, RngExt};
use std::fmt::{Debug, Formatter};
#[cfg(test)]
use strum::EnumCount;
use strum_macros::{Display, EnumCount};

/// Storage format of one vector component.
#[derive(Clone, Copy, EnumCount, Display)]
#[repr(u8)]
pub enum VectorEncoding {
  /// Stores one signed 8-bit component per byte. Rust buffers hold the raw bits in `u8`.
  /// Higher-precision inputs must fit the signed range `-128..=127` before conversion.
  /// This can reduce storage and speed up search at the cost of precision.
  BYTE(usize),

  /// Stores each component as an IEEE 754 binary32 value (`f32`).
  FLOAT32(usize),
}

impl VectorEncoding {
  /// Returns the width of one component, determined by the variant. A dense vector’s
  /// raw data occupies `dimension * byte_size` bytes before any codec overhead.
  pub const fn byte_size(&self) -> usize {
    match self {
      VectorEncoding::BYTE(_) => 1,
      VectorEncoding::FLOAT32(_) => 4,
    }
  }
  pub const fn ordinal(&self) -> i32 {
    match self {
      VectorEncoding::BYTE(_) => 0,
      VectorEncoding::FLOAT32(_) => 1,
    }
  }
  pub const fn from_repr(repr: u8) -> Option<Self> {
    match repr {
      0 => Some(VectorEncoding::BYTE(1)),
      1 => Some(VectorEncoding::FLOAT32(4)),
      _ => None,
    }
  }
  pub const fn values() -> &'static [VectorEncoding] {
    &[VectorEncoding::BYTE(1), VectorEncoding::FLOAT32(4)]
  }
  #[cfg(test)]
  pub fn random<R: Rng + ?Sized>(rng: &mut R) -> Self {
    Self::values()[rng.random_range(0..Self::COUNT)]
  }
}

impl Debug for VectorEncoding {
  fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self, formatter)
  }
}

impl PartialEq for VectorEncoding {
  fn eq(&self, other: &Self) -> bool {
    matches!(
      (self, other),
      (VectorEncoding::BYTE(_), VectorEncoding::BYTE(_))
        | (VectorEncoding::FLOAT32(_), VectorEncoding::FLOAT32(_))
    )
  }
}

impl Eq for VectorEncoding {}

impl Default for VectorEncoding {
  fn default() -> Self {
    VectorEncoding::BYTE(1)
  }
}
