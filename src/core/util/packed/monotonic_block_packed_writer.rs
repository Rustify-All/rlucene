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
use crate::core::store::DataOutput;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::packed::PackedInts;
use crate::core::util::packed::abstract_block_packed_writer::{
  AbstractBlockPackedWriterBase, write_values,
};
use crate::core::util::packed::monotonic_block_packed_reader::expected;
/// A writer for large monotonically increasing sequences of positive longs.
///
/// The sequence is divided into fixed-size blocks, and for each block, values
/// are modeled after a linear function `f(x) = A * x + B`. The block encodes
/// deltas from the expected values computed from this function using as few
/// bits as possible.
///
/// # Format
///
/// - `<Block>^BlockCount`
/// - `BlockCount`: ⌈ ValueCount / BlockSize ⌉
/// - `Block`: `<Header, (Ints)>`
/// - `Header`: `<B, A, BitsPerValue>`
///   - `B`: The `B` from `f(x) = A * x + B` encoded using
///     [`BitUtil::zig_zag_encode_i64`](crate::core::util::bit_util::BitUtil::zig_zag_encode_i64)
///     with [`DataOutput::write_vlong`].
///   - `A`: The `A` from `f(x) = A * x + B` encoded as `f32` bits with NaNs canonicalized
///     and written as a 4-byte integer with [`DataOutput::write_int`].
///   - `BitsPerValue`: A variable-length integer written with
///     [`DataOutput::write_vint`].
/// - `Ints`: If `BitsPerValue` is `0`, then there is nothing to read, and all
///   values perfectly match the result of the function. Otherwise, these are
///   the packed deltas from the expected values (computed from the function)
///   using exactly `BitsPerValue` bits per value.
///
/// # See Also
/// - [`MonotonicBlockPackedReader`](crate::core::util::packed::monotonic_block_packed_reader::MonotonicBlockPackedReader)
///
/// Internal API.
pub struct MonotonicBlockPackedWriter;
impl AbstractBlockPackedWriterBase for MonotonicBlockPackedWriter {
  fn flush<DO>(
    &mut self,
    out: &mut DO,
    off: &mut usize,
    values: &mut [i64],
    blocks: &mut Vec<u8>,
  ) -> Result<()>
  where
    DO: DataOutput,
  {
    debug_assert!(*off > 0);
    let avg = if *off == 1 {
      0.0f32
    } else {
      values[*off - 1].wrapping_sub(values[0]) as f32 / (*off - 1) as f32
    };

    let mut min = values[0];
    // Lower the intercept as needed so each predicted value is at most the actual value, allowing
    // zero deltas.
    for (i, &actual) in values.iter().enumerate().skip(1).take(*off - 1) {
      let expected = expected(min, avg, i);
      if expected > actual {
        min = min.wrapping_sub(expected.wrapping_sub(actual));
      }
    }
    let mut max_delta = 0;
    for (i, value) in values.iter_mut().take(*off).enumerate() {
      *value = value.wrapping_sub(expected(min, avg, i));
      max_delta = max_delta.max(*value);
    }
    out.write_zlong(min)?;
    out.write_int(BitUtil::float_to_int_bits(avg))?;

    if max_delta == 0 {
      out.write_vint(0)?;
    } else {
      let bits_required = PackedInts::bits_required(max_delta)?;
      out.write_vint(bits_required)?;
      write_values(bits_required, out, blocks, values, *off)?;
    }
    *off = 0;
    Ok(())
  }

  fn add(&mut self, value: i64) {
    debug_assert!(value >= 0);
  }
}
