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

use crate::core::store::data_input_ext::DataInputExt;
use std::fmt::{Display, Formatter};
use std::rc::Rc;

use crate::core::store::{DataInput, DataOutput};
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::fst::{BytesReader, BytesReaderEnum2};
use crate::core::util::fst_impl::fst_reader::FstReader;
use crate::core::util::fst_impl::read_write_data_output::{BytesReaderImpl, ReadWriteDataOutput};
use crate::core::util::fst_impl::reverse_bytes_reader::ReverseBytesReader;
use crate::core::util::ram_usage_estimator::size_of_vec;

pub enum OnHeapFSTBytesReader<R = ReverseBytesReader, B = BytesReaderImpl> {
  Reverse { reader: R, bytes_array: bool },
  Blocks(B),
}

impl<R: BytesReader, B: BytesReader> Display for OnHeapFSTBytesReader<R, B> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Reverse {
        reader,
        bytes_array,
      } => write!(
        f,
        "BytesReaderEnum({}: {})",
        if *bytes_array { "F" } else { "S" },
        reader.get_position()
      ),
      Self::Blocks(reader) => {
        write!(f, "BytesReaderEnum(S: {})", reader.get_position())
      },
    }
  }
}

impl<R: BytesReader, B: BytesReader> DataInput for OnHeapFSTBytesReader<R, B> {
  fn read_byte(&mut self) -> Result<u8> {
    match self {
      Self::Reverse { reader, .. } => reader.read_byte(),
      Self::Blocks(reader) => reader.read_byte(),
    }
  }

  fn get_bytes<'a>(&'a mut self, len: usize) -> Result<std::borrow::Cow<'a, [u8]>> {
    match self {
      Self::Reverse { reader, .. } => DataInput::get_bytes(reader, len),
      Self::Blocks(reader) => DataInput::get_bytes(reader, len),
    }
  }

  fn read_bytes(&mut self, b: &mut [u8], offset: usize, len: usize) -> Result<()> {
    match self {
      Self::Reverse { reader, .. } => reader.read_bytes(b, offset, len),
      Self::Blocks(reader) => reader.read_bytes(b, offset, len),
    }
  }

  fn read_group_vint(&mut self, dst: &mut [i32], offset: usize) -> Result<()> {
    match self {
      Self::Reverse { reader, .. } => reader.read_group_vint(dst, offset),
      Self::Blocks(reader) => reader.read_group_vint(dst, offset),
    }
  }

  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    match self {
      Self::Reverse { reader, .. } => reader.skip_bytes(num_bytes),
      Self::Blocks(reader) => reader.skip_bytes(num_bytes),
    }
  }
}

impl<R: BytesReader, B: BytesReader> DataInputExt for OnHeapFSTBytesReader<R, B> {}

impl<R: BytesReader, B: BytesReader> BytesReader for OnHeapFSTBytesReader<R, B> {
  fn get_position(&self) -> i64 {
    match self {
      Self::Reverse { reader, .. } => reader.get_position(),
      Self::Blocks(reader) => reader.get_position(),
    }
  }

  fn set_position(&mut self, pos: i64) {
    match self {
      Self::Reverse { reader, .. } => reader.set_position(pos),
      Self::Blocks(reader) => reader.set_position(pos),
    }
  }
}

/// Stores FST bytes on the heap in one buffer or in blocks.
pub struct OnHeapFSTStore {
  /// Stores FSTs larger than `1 << max_block_bits` bytes.
  data_output: Option<ReadWriteDataOutput>,
  /// Stores an FST that fits in a single block.
  bytes_array: Option<Rc<Vec<u8>>>,
}

impl OnHeapFSTStore {
  pub fn new<DI>(max_block_bits: i32, input: &mut DI, num_bytes: i64) -> Result<Self>
  where
    DI: DataInput,
  {
    if !(1..=30).contains(&max_block_bits) {
      return Err(LuceneError::illegal_argument(format!(
        "max_block_bits should be in 1..=30; got {max_block_bits}"
      )));
    }

    if num_bytes > (1_i64 << max_block_bits) {
      // An FST larger than the configured block size requires multiple pages.
      let mut data_output = ReadWriteDataOutput::new(max_block_bits, false)?;
      data_output.copy_bytes(input, num_bytes as usize)?;
      data_output.freeze()?;
      Ok(Self {
        data_output: Some(data_output),
        bytes_array: None,
      })
    } else {
      // A single contiguous block lets the reverse reader avoid page lookups.
      let bytes_array = input.get_bytes(num_bytes as usize)?.into_owned();
      Ok(Self {
        data_output: None,
        bytes_array: Some(Rc::new(bytes_array)),
      })
    }
  }
}
impl Accountable for OnHeapFSTStore {
  fn ram_bytes_used(&self) -> Result<i64> {
    if let Some(bytes_array) = &self.bytes_array {
      Ok(
        (std::mem::size_of_val(bytes_array.as_ref()) as i64)
          .saturating_add(size_of_vec(bytes_array.as_ref())),
      )
    } else if let Some(data_output) = &self.data_output {
      data_output.ram_bytes_used()
    } else {
      Ok(0)
    }
  }
}

impl FstReader for OnHeapFSTStore {
  type FstBytesReader = OnHeapFSTBytesReader;

  fn get_reverse_bytes_reader(&self) -> Result<Self::FstBytesReader> {
    if let Some(bytes_array) = &self.bytes_array {
      return Ok(OnHeapFSTBytesReader::Reverse {
        reader: ReverseBytesReader::new(bytes_array.clone()),
        bytes_array: true,
      });
    }

    if let Some(data_output) = &self.data_output {
      match data_output.get_reverse_bytes_reader()? {
        BytesReaderEnum2::A(reader) => Ok(OnHeapFSTBytesReader::Blocks(reader)),
        BytesReaderEnum2::B(reader) => Ok(OnHeapFSTBytesReader::Reverse {
          reader,
          bytes_array: false,
        }),
      }
    } else {
      Err(LuceneError::illegal_state(
        "OnHeapFSTStore has neither bytes_array nor data_output",
      ))
    }
  }
  // Note: After calling get_reverse_bytes_reader, the ownership of data_output
  // will be moved.
  fn write_to<DO>(&self, out: &mut DO) -> Result<()>
  where
    DO: DataOutput,
  {
    if let Some(data_output) = &self.data_output {
      data_output.write_to(out)?;
    } else if let Some(bytes_array) = &self.bytes_array {
      let len = bytes_array.len();
      out.write_bytes_range(bytes_array, 0, len)?;
    } else {
      return Err(LuceneError::illegal_state("OnHeapFSTStore is empty"));
    }
    Ok(())
  }
}
