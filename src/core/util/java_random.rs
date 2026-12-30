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
/// Reproduces the 48-bit `java.util.Random` sequence for deterministic sampling.
pub(crate) struct JavaRandom {
  seed: u64,
}

impl JavaRandom {
  const MULTIPLIER: u64 = 0x5DEECE66D;
  const ADDEND: u64 = 0xB;
  const MASK: u64 = (1u64 << 48) - 1;

  pub(crate) fn new(seed: i64) -> Self {
    Self {
      seed: ((seed as u64) ^ Self::MULTIPLIER) & Self::MASK,
    }
  }

  fn next(&mut self, bits: u32) -> i32 {
    self.seed = self
      .seed
      .wrapping_mul(Self::MULTIPLIER)
      .wrapping_add(Self::ADDEND)
      & Self::MASK;
    (self.seed >> (48 - bits)) as i32
  }

  pub(crate) fn next_int(&mut self, bound: i32) -> i32 {
    debug_assert!(bound > 0);
    // For a power of two, take the high bits of the draw.
    if bound.isolate_lowest_one() == bound {
      return (((bound as i64) * (self.next(31) as i64)) >> 31) as i32;
    }
    loop {
      let bits = self.next(31);
      let value = bits % bound;
      // Reject the incomplete group at the top of the 31-bit range. Signed
      // overflow here reproduces the rejection test used by java.util.Random.
      if bits.wrapping_sub(value).wrapping_add(bound - 1) >= 0 {
        return value;
      }
    }
  }

  pub(crate) fn next_double(&mut self) -> f64 {
    // Two successive draws supply the high 26 and low 27 bits of the fraction.
    let bits = (i64::from(self.next(26)) << 27) + i64::from(self.next(27));
    bits as f64 / ((1_u64 << 53) as f64)
  }
}
