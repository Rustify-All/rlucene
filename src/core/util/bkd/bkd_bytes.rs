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

use crate::core::util::ToInt;
use crate::core::util::array_util::{
  ByteArrayComparator, U32byteArrayComparator, U64byteArrayComparator,
};
use crate::core::util::bkd::bkd_util::{BKDUtil, ByteArrayPredicate};

#[cfg(test)]
pub(crate) const RUNTIME_BKD_WIDTH: usize = usize::MAX;

/// Compares one packed BKD dimension at a time. The fixed-width paths use
/// `N = 8` for long and double points and `N = 4` for integer, float and
/// latitude/longitude points and shapes. Other widths use `N = 0` and the
/// runtime byte count.
#[derive(Clone, Copy)]
pub(crate) struct BKDBytes<const N: usize> {
  num_bytes: usize,
}

impl<const N: usize> BKDBytes<N> {
  pub(crate) fn new(num_bytes: usize) -> Self {
    Self { num_bytes }
  }

  #[cfg(test)]
  #[inline]
  fn fixed_width(&self) -> usize {
    if N == RUNTIME_BKD_WIDTH {
      return self.num_bytes;
    }
    N
  }
}

impl<const N: usize> ByteArrayComparator for BKDBytes<N> {
  /// Compares the configured number of bytes at each offset in unsigned order.
  fn compare(&self, a: &[u8], a_i: usize, b: &[u8], b_i: usize) -> i32 {
    #[cfg(not(test))]
    let width = N;
    #[cfg(test)]
    let width = self.fixed_width();
    if width == 8 {
      U64byteArrayComparator.compare(a, a_i, b, b_i)
    } else if width == 4 {
      U32byteArrayComparator.compare(a, a_i, b, b_i)
    } else {
      a[a_i..a_i + self.num_bytes]
        .cmp(&b[b_i..b_i + self.num_bytes])
        .to_int()
    }
  }
}

/// Computes the number of common leading bytes in two dimension values
/// starting at the supplied offsets, up to the configured width.
pub(crate) struct BKDPrefix<const N: usize>(pub(crate) BKDBytes<N>);

impl<const N: usize> ByteArrayComparator for BKDPrefix<N> {
  fn compare(&self, a: &[u8], a_i: usize, b: &[u8], b_i: usize) -> i32 {
    #[cfg(not(test))]
    let width = N;
    #[cfg(test)]
    let width = self.0.fixed_width();
    if width == 8 {
      BKDUtil::common_prefix_length8(a, a_i, b, b_i)
    } else if width == 4 {
      BKDUtil::common_prefix_length4(a, a_i, b, b_i)
    } else {
      BKDUtil::common_prefix_length_n(a, a_i, b, b_i, self.0.num_bytes)
    }
  }
}

/// Tests whether the two dimension values starting at the supplied offsets
/// are identical over the configured number of bytes.
pub(crate) struct BKDEquals<const N: usize>(pub(crate) BKDBytes<N>);

impl<const N: usize> ByteArrayPredicate for BKDEquals<N> {
  /// Compares one dimension starting at `a_i` and `b_i`.
  fn test(&self, a: &[u8], a_i: usize, b: &[u8], b_i: usize) -> bool {
    #[cfg(not(test))]
    let width = N;
    #[cfg(test)]
    let width = self.0.fixed_width();
    if width == 8 {
      BKDUtil::equals8(a, a_i, b, b_i)
    } else if width == 4 {
      BKDUtil::equals4(a, a_i, b, b_i)
    } else {
      a[a_i..a_i + self.0.num_bytes] == b[b_i..b_i + self.0.num_bytes]
    }
  }
}
