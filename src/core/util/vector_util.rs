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
use crate::core::internal::vectorization::default_vector_util_support::DefaultVectorUtilSupport;
use crate::core::internal::vectorization::vector_util_support::VectorUtilSupport;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};

// The backend is a stateless concrete type selected at compile time.
// Static initialization avoids a lazy-initialization check on every score.
pub static VECTOR_UTIL: VectorUtil = VectorUtil {
  impl_: DefaultVectorUtilSupport,
};

/// Operations on numeric arrays, especially vector algebra such as dot products.
/// [`VECTOR_UTIL`] uses the Rust backend selected at compile time.
///
/// The default backend chooses the SIMD width from the target features enabled
/// at compile time. For floating-point operations it uses
/// [fused multiply-add](https://en.wikipedia.org/wiki/Fused_multiply%E2%80%93add)
/// for both scalar and vector calculations when the target enables `fma` or
/// when targeting AArch64 with NEON outside macOS. Otherwise it uses separate
/// multiplication and addition. The choice can affect rounding.
pub struct VectorUtil {
  impl_: DefaultVectorUtilSupport,
}

impl VectorUtil {
  const EPSILON: f64 = 1e-4f64;
  // Use 32-bit population counts on AArch64 and 64-bit counts elsewhere.
  // Lucene chose this split because 64-bit counts failed to vectorize on ARM
  // but were fastest on x86-64 in its benchmarks (OpenJDK JDK-8336000).
  const XOR_BIT_COUNT_STRIDE_AS_INT: bool = cfg!(target_arch = "aarch64");

  /// Returns the dot product of `a` and `b`.
  /// Returns an `IllegalArgument` error if their dimensions differ.
  #[inline]
  pub fn dot_product_f32(&self, a: &[f32], b: &[f32]) -> Result<f32> {
    if a.len() != b.len() {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!={}",
        a.len(),
        b.len()
      )));
    }
    let r = self.impl_.dot_product_f32(a, b);
    debug_assert!(r.is_finite());
    Ok(r)
  }

  /// Returns the cosine similarity of `a` and `b`.
  /// Returns an `IllegalArgument` error if their dimensions differ.
  #[inline]
  pub fn cosine_f32(&self, a: &[f32], b: &[f32]) -> Result<f32> {
    if a.len() != b.len() {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!={}",
        a.len(),
        b.len()
      )));
    }
    let r = self.impl_.cosine_f32(a, b);
    debug_assert!(r.is_finite());
    Ok(r)
  }

  /// Returns the cosine similarity of `a` and `b`, treating bytes as signed.
  /// Returns an `IllegalArgument` error if their dimensions differ.
  pub fn cosine_u8(&self, a: &[u8], b: &[u8]) -> Result<f32> {
    if a.len() != b.len() {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!={}",
        a.len(),
        b.len()
      )));
    }
    Ok(self.impl_.cosine_u8(a, b))
  }

  /// Returns the sum of squared differences of `a` and `b`.
  /// Returns an `IllegalArgument` error if their dimensions differ.
  #[inline]
  pub fn square_distance_f32(&self, a: &[f32], b: &[f32]) -> Result<f32> {
    if a.len() != b.len() {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!={}",
        a.len(),
        b.len()
      )));
    }
    let r = self.impl_.square_distance_f32(a, b);
    debug_assert!(r.is_finite());
    Ok(r)
  }

  /// Returns the sum of squared differences of `a` and `b`, treating bytes as signed.
  /// Returns an `IllegalArgument` error if their dimensions differ.
  #[inline]
  pub fn square_distance_u8(&self, a: &[u8], b: &[u8]) -> Result<i32> {
    if a.len() != b.len() {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!={}",
        a.len(),
        b.len()
      )));
    }
    Ok(self.impl_.square_distance_u8(a, b))
  }

  /// Normalizes `v` in place to unit length by dividing by its L2 norm.
  /// Returns an `IllegalArgument` error for a zero vector.
  pub fn l2normalize(v: &mut [f32]) -> Result<()> {
    Self::l2normalize_with(v, true)
  }

  pub fn is_unit_vector(&self, v: &[f32]) -> bool {
    let l1norm = self.impl_.dot_product_f32(v, v) as f64;
    (l1norm - 1.0f64).abs() <= Self::EPSILON
  }

  /// Normalizes `v` in place to unit length by dividing by its L2 norm.
  /// If every component is zero, `throw_on_zero` selects between returning
  /// an `IllegalArgument` error (`true`) and leaving the vector unchanged (`false`).
  pub fn l2normalize_with(v: &mut [f32], throw_on_zero: bool) -> Result<()> {
    let l1norm = VECTOR_UTIL.impl_.dot_product_f32(v, v) as f64;
    if l1norm == 0.0 {
      if throw_on_zero {
        return Err(LuceneError::illegal_argument(
          "Cannot normalize a zero-length vector",
        ));
      }
      return Ok(());
    }

    if (l1norm - 1.0f64).abs() <= Self::EPSILON {
      return Ok(());
    }

    let l2norm = l1norm.sqrt() as f32;
    for value in v.iter_mut() {
      *value /= l2norm;
    }
    Ok(())
  }

  /// Adds the components of `v` to the destination vector `u` in place.
  pub fn add(u: &mut [f32], v: &[f32]) -> Result<()> {
    for i in 0..u.len() {
      u[i] += v[i];
    }
    Ok(())
  }

  /// Returns the dot product of `a` and `b`, treating bytes as signed.
  /// Returns an `IllegalArgument` error if their dimensions differ.
  pub fn dot_product_u8(&self, a: &[u8], b: &[u8]) -> Result<i32> {
    if a.len() != b.len() {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!={}",
        a.len(),
        b.len()
      )));
    }
    Ok(self.impl_.dot_product_u8(a, b))
  }

  pub fn int4_dot_product(&self, a: &[u8], b: &[u8]) -> Result<i32> {
    if a.len() != b.len() {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!={}",
        a.len(),
        b.len()
      )));
    }
    Ok(self.impl_.int4_dot_product(a, false, b, false))
  }

  /// Returns the dot product of two vectors of four-bit values in `0..=15`.
  /// The first vector, `unpacked`, has even length. The second, `packed`, stores
  /// two values per byte and has length `(unpacked.len() + 1) / 2`.
  ///
  /// For `n = packed.len()`, byte `i` pairs element `i` from the first half
  /// of the raw vector with element `n + i` from the second half.
  ///
  /// ```text
  /// packed[0]     = (raw[0]     << 4) | raw[n]
  /// packed[1]     = (raw[1]     << 4) | raw[n + 1]
  /// ...
  /// packed[n - 1] = (raw[n - 1] << 4) | raw[2 * n - 1]
  /// ```
  pub fn int4_dot_product_packed(&self, unpacked: &[u8], packed: &[u8]) -> Result<i32> {
    if packed.len() != ((unpacked.len() + 1) >> 1) {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!= 2 * {}",
        unpacked.len(),
        packed.len()
      )));
    }
    Ok(self.impl_.int4_dot_product(unpacked, false, packed, true))
  }

  /// Counts the differing bits in two equal-dimensional byte vectors by
  /// summing the set bits in their XOR. Signedness does not affect the bit count.
  pub fn xor_bit_count(&self, a: &[u8], b: &[u8]) -> Result<i32> {
    if a.len() != b.len() {
      return Err(LuceneError::illegal_argument(format!(
        "vector dimensions differ: {}!={}",
        a.len(),
        b.len()
      )));
    }
    if Self::XOR_BIT_COUNT_STRIDE_AS_INT {
      Ok(self.xor_bit_count_int(a, b))
    } else {
      Ok(self.xor_bit_count_long(a, b))
    }
  }

  /// Counts set bits in the XOR four bytes at a time.
  pub(crate) fn xor_bit_count_int(&self, a: &[u8], b: &[u8]) -> i32 {
    let mut distance = 0u32;
    let mut i = 0usize;
    let stride = u32::BITS as usize / 8;
    let upper_bound = a.len() & !(stride - 1);

    while i < upper_bound {
      let lhs = BitUtil::get_i32_le(a, i);
      let rhs = BitUtil::get_i32_le(b, i);
      distance = distance.wrapping_add((lhs ^ rhs).count_ones());
      i += stride;
    }

    // Count the remaining bytes after the last full word.
    while i < a.len() {
      distance = distance.wrapping_add((a[i] ^ b[i]).count_ones());
      i += 1;
    }

    distance as i32
  }

  /// Counts set bits in the XOR eight bytes at a time.
  pub(crate) fn xor_bit_count_long(&self, a: &[u8], b: &[u8]) -> i32 {
    let mut distance = 0u32;
    let mut i = 0usize;
    let stride = BitUtil::LONG_BYTES;
    let upper_bound = a.len() & !(stride - 1);

    while i < upper_bound {
      let lhs = BitUtil::get_i64_le(a, i);
      let rhs = BitUtil::get_i64_le(b, i);
      distance = distance.wrapping_add((lhs ^ rhs).count_ones());
      i += stride;
    }

    // Count the remaining bytes after the last full word.
    while i < a.len() {
      distance = distance.wrapping_add((a[i] ^ b[i]).count_ones());
      i += 1;
    }

    distance as i32
  }

  /// Returns the dot product of equal-dimensional signed byte vectors `a`
  /// and `b`, scaled to the score range `[0, 1]`.
  pub fn dot_product_score(&self, a: &[u8], b: &[u8]) -> Result<f32> {
    // Divide by 2 * 2^14 * len. The largest absolute product of two signed bytes is 2^14.
    let denom = (a.len() as i32).wrapping_mul(1 << 15) as f32;
    Ok(0.5f32 + self.dot_product_u8(a, b)? as f32 / denom)
  }

  /// Scales the raw dot product `vector_dot_product_similarity` to prevent
  /// negative scores in maximum inner product search.
  pub fn scale_max_inner_product_score(vector_dot_product_similarity: f32) -> f32 {
    if vector_dot_product_similarity < 0.0 {
      return 1.0 / (1.0 + -vector_dot_product_similarity);
    }
    vector_dot_product_similarity + 1.0
  }

  /// Checks if a float vector only has finite components.
  ///
  /// # Arguments
  ///
  /// * `v` — floating-point components to check without changing the input.
  ///
  /// # Errors
  ///
  /// Returns [`LuceneErrorKind::IllegalArgument`](crate::core::util::error::lucene_error::LuceneErrorKind::IllegalArgument)
  /// if any component is infinite or NaN.
  #[inline]
  pub fn check_finite(v: &[f32]) -> Result<()> {
    use wide::{bytemuck::cast, u32x16};

    let (groups, tail) = v.as_chunks::<16>();
    for (g, group) in groups.iter().enumerate() {
      let bits: u32x16 = cast(*group);
      if (bits << 1_u32).reduce_max() >= 0xff00_0000_u32 {
        for (j, &value) in group.iter().enumerate() {
          if !value.is_finite() {
            let i = g * 16 + j;
            return Err(LuceneError::illegal_argument(format!(
              "non-finite value at vector[{}]={}",
              i, value
            )));
          }
        }
      }
    }
    for (j, &value) in tail.iter().enumerate() {
      if !value.is_finite() {
        let i = groups.len() * 16 + j;
        return Err(LuceneError::illegal_argument(format!(
          "non-finite value at vector[{}]={}",
          i, value
        )));
      }
    }
    Ok(())
  }

  /// Given a sorted prefix `buffer[..to]`, returns the first index in
  /// `from..to` whose value is at least `target`, or `to` if none exists.
  pub fn find_next_geq(&self, buffer: &[i32], target: i32, from: usize, to: usize) -> usize {
    debug_assert!({
      let mut ok = true;
      for i in 0..to.saturating_sub(1) {
        if buffer[i] > buffer[i + 1] {
          ok = false;
          break;
        }
      }
      ok
    });

    self.impl_.find_next_geq(buffer, target, from, to)
  }
}
