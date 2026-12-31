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
use crate::core::index::index_reader::Identity;
use crate::core::util::HasIdentity;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;
use std::sync::LazyLock;

/// Unicode properties used by character tokenizers. Keep the version and whitespace list together
/// when updating from the Lucene data generated with ICU4J 74.2.
pub struct UnicodeProps;

impl UnicodeProps {
  /// Version of the Unicode data generated from ICU4J 74.2.
  pub const UNICODE_VERSION: &'static str = "15.1.0.0";

  /// Code points with the Unicode White_Space property.
  pub const WHITESPACE: &'static LazyLock<UnicodeWhitespaceBits> = {
    static WHITESPACE: LazyLock<UnicodeWhitespaceBits> = LazyLock::new(|| {
      expect_invariant!(
        UnicodeProps::create_bits(&[
          0x0009, 0x000A, 0x000B, 0x000C, 0x000D, 0x0020, 0x0085, 0x00A0, 0x1680, 0x2000, 0x2001,
          0x2002, 0x2003, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200A, 0x2028, 0x2029,
          0x202F, 0x205F, 0x3000,
        ]),
        "the generated whitespace code points are nonempty and sorted"
      )
    });
    &WHITESPACE
  };

  fn create_bits(codepoints: &[usize]) -> Result<UnicodeWhitespaceBits> {
    let len = codepoints[codepoints.len() - 1] + 1;
    let mut bitset = SparseFixedBitSet::new(len)?;
    for &i in codepoints {
      bitset.set(i)?;
    }
    Ok(UnicodeWhitespaceBits { len, bitset })
  }
}

/// Read-only Unicode bits with storage only through the last set code point.
pub struct UnicodeWhitespaceBits {
  len: usize,
  bitset: SparseFixedBitSet,
}

impl HasIdentity for UnicodeWhitespaceBits {
  fn identity(&self) -> &Identity {
    self.bitset.identity()
  }
}

impl Bits for UnicodeWhitespaceBits {
  #[inline]
  fn get(&self, index: usize) -> Result<bool> {
    Ok(index < self.len && self.bitset.get(index)?)
  }

  /// The logical bit set spans the entire Unicode code point range.
  fn length(&self) -> usize {
    0x10ffff + 1
  }
}
