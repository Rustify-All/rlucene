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
use crate::core::codecs::lucene101::for_util::ForUtil;
use crate::core::internal::vectorization::posting_decoding_util::PostingDecodingUtil;
use crate::core::store::{DataInput, DataOutput, IndexInput};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::long_heap::LongHeap;
use crate::core::util::packed::PackedInts;
/// Encodes blocks of 128 nonnegative integers. A block can store up to
/// seven exceptional values using a byte for the index and a byte for
/// the patch applied to each value.
pub(crate) struct PForUtil {
  for_util: ForUtil,
  top: Option<LongHeap>,
}
impl PForUtil {
  pub(crate) const MAX_EXCEPTIONS: usize = 7;

  pub(crate) fn new() -> Self {
    Self {
      for_util: ForUtil::new(),
      top: None,
    }
  }

  pub(crate) fn all_equal(arr: &[i32]) -> bool {
    if arr.len() >= ForUtil::BLOCK_SIZE {
      let expected = wide::i32x8::splat(arr[0]);
      if !wide::i32x8::from_array(arr[..8].as_chunks::<8>().0[0])
        .simd_eq(expected)
        .all()
      {
        return false;
      }
      let (groups, tail) = arr[8..ForUtil::BLOCK_SIZE].as_chunks::<16>();
      let expected16 = wide::i32x16::splat(arr[0]);
      for &chunk in groups {
        if !wide::i32x16::from_array(chunk).simd_eq(expected16).all() {
          return false;
        }
      }
      wide::i32x8::from_array(tail.as_chunks::<8>().0[0])
        .simd_eq(expected)
        .all()
    } else {
      for i in 1..ForUtil::BLOCK_SIZE {
        if arr[i] != arr[0] {
          return false;
        }
      }
      true
    }
  }
  /// Encodes 128 values into `out`, using `ints` as scratch space.
  /// The header's high three bits give the number of exceptions. The low
  /// five bits give the packed width, or zero for a single repeated VInt.
  pub(crate) fn encode<O>(&mut self, ints: &mut [i32], out: &mut O) -> Result<()>
  where
    O: DataOutput,
  {
    if ints.len() >= ForUtil::BLOCK_SIZE
      && (0..=u8::MAX as i32).contains(&ints[0])
      && Self::all_equal(ints)
    {
      out.write_byte(0)?;
      return out.write_vint(ints[0]);
    }

    // Keep the largest values plus one more to set the bit width for the non-exceptional
    // values.
    let top = match &mut self.top {
      Some(top) => top,
      slot => slot.insert(LongHeap::new(Self::MAX_EXCEPTIONS + 1)?),
    };
    // Also reset after an earlier encode returned an error.
    top.clear();
    for &v in &ints[..=Self::MAX_EXCEPTIONS] {
      top.push(v as i64)?;
    }

    let mut top_value = top.top();
    for chunk in ints[Self::MAX_EXCEPTIONS + 1..ForUtil::BLOCK_SIZE]
      .as_chunks::<8>()
      .0
    {
      let values = wide::i32x8::from_array(*chunk);
      if values.simd_gt(wide::i32x8::splat(top_value as i32)).any() {
        for &v in chunk {
          if v as i64 > top_value {
            top_value = top.update_top(v as i64);
          }
        }
      }
    }

    let mut max = 0;
    for i in 1..=top.size() {
      max = max.max(top.get(i));
    }

    let max_bits_required = PackedInts::bits_required(max)?;
    // A patch stores the high bits in one byte. The packed values must
    // retain all but at most eight bits of the largest input.
    let patched_bits_required =
      std::cmp::max(PackedInts::bits_required(top_value)?, max_bits_required - 8);

    let mut num_exceptions = 0;
    let max_unpatched_value = (1i64 << patched_bits_required) - 1;
    for i in 2..=top.size() {
      if top.get(i) > max_unpatched_value {
        num_exceptions += 1;
      }
    }

    let mut exceptions = [0u8; Self::MAX_EXCEPTIONS * 2];
    if num_exceptions > 0 {
      let mut exception_count = 0;
      if max_unpatched_value <= i32::MAX as i64 {
        let bound = wide::i32x4::splat(max_unpatched_value as i32);
        for (block, chunk) in ints[..ForUtil::BLOCK_SIZE]
          .as_chunks_mut::<4>()
          .0
          .iter_mut()
          .enumerate()
        {
          let values = wide::i32x4::from_array([chunk[0], chunk[1], chunk[2], chunk[3]]);
          let mut mask = values.simd_gt(bound).to_bitmask();
          while mask != 0 {
            let lane = mask.trailing_zeros() as usize;
            let v = &mut chunk[lane];
            exceptions[exception_count * 2] = (block * 4 + lane) as u8;
            exceptions[exception_count * 2 + 1] = (*v as u64 >> patched_bits_required) as u8;
            *v = ((*v as i64) & max_unpatched_value) as i32;
            exception_count += 1;
            mask &= mask - 1;
          }
        }
      } else {
        for (i, v) in ints.iter_mut().enumerate().take(ForUtil::BLOCK_SIZE) {
          if *v as i64 > max_unpatched_value {
            exceptions[exception_count * 2] = i as u8;
            exceptions[exception_count * 2 + 1] = (*v as u64 >> patched_bits_required) as u8;
            *v = ((*v as i64) & max_unpatched_value) as i32;
            exception_count += 1;
          }
        }
      }
      debug_assert!(exception_count == num_exceptions)
    }

    // For a repeated base value, width zero means the decoder ORs each
    // patch directly into the base. Shift the patches into place here.
    if Self::all_equal(ints) && max_bits_required <= 8 {
      for i in 0..num_exceptions {
        exceptions[2 * i + 1] = ((exceptions[2 * i + 1] as i32) << patched_bits_required) as u8;
      }
      out.write_byte((num_exceptions << 5) as u8)?;
      out.write_vint(ints[0])?;
    } else {
      let token = (num_exceptions << 5) | (patched_bits_required as usize);
      out.write_byte(token as u8)?;
      self.for_util.encode(ints, patched_bits_required, out)?;
    }

    let len = num_exceptions * 2;
    debug_assert!(len <= i32::MAX as usize);
    out.write_bytes_with_len(&exceptions, len)?;
    Ok(())
  }

  /// Decode 128 integers into `ints`.
  pub(crate) fn decode<I>(
    &mut self,
    pdu: &mut PostingDecodingUtil<I>,
    ints: &mut [i32],
  ) -> Result<()>
  where
    I: IndexInput,
  {
    let token = pdu.input.read_byte()?;
    let bits_per_value = token & 0x1f;

    if bits_per_value == 0 {
      let value = pdu.input.read_vint()?;
      ints[..ForUtil::BLOCK_SIZE].fill(value);
    } else {
      self.for_util.decode(bits_per_value as i32, pdu, ints)?;
    }
    let num_exceptions = (token >> 5) as usize;
    let input = &mut pdu.input;
    for _ in 0..num_exceptions {
      let index = input.read_byte()? as usize;
      let patch = input.read_byte()? as i32;
      ints[index] |= patch << bits_per_value;
    }

    Ok(())
  }

  /// Skips the repeated value or packed block, then the two bytes for
  /// each exception, without reconstructing the 128 values.
  pub(crate) fn skip<I>(input: &mut I) -> Result<()>
  where
    I: DataInput,
  {
    let token = input.read_byte()? as i32;
    let bits_per_value = token & 0x1f;
    let num_exceptions = (token as u32 >> 5) as i32;

    if bits_per_value == 0 {
      input.read_vlong()?;
      input.skip_bytes((num_exceptions << 1) as i64)?;
    } else {
      let skip = (ForUtil::num_bytes(bits_per_value)) + (num_exceptions << 1);
      input.skip_bytes(skip as i64)?;
    }

    Ok(())
  }
}
