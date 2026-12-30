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

use crc32fast::Hasher;

use crate::core::store::check_sum_index_input::{ChecksumIndexInput, SKIP_BUFFER_SIZE};
use crate::core::store::dummy::dummy_index_input::DummyIndexInput;
use crate::core::store::index_input::IndexInput;
use crate::core::store::{BufferedChecksum, Checksum, DataInput, HasherChecksum};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::group_vint_util::GroupVIntUtil;

/// Wraps an input and computes a buffered CRC-32 over the bytes read, including
/// bytes consumed by forward seeks. Cloning and random-access slices are
/// unsupported.
pub struct BufferedChecksumIndexInput<T> {
  main: T,
  digest: BufferedChecksum<HasherChecksum>,
}
impl<T> BufferedChecksumIndexInput<T> {
  /// Wraps `main` and accumulates a buffered checksum as bytes are read.
  pub fn new(main: T) -> BufferedChecksumIndexInput<T> {
    let digest = BufferedChecksum::new(HasherChecksum::new(Hasher::new()));
    BufferedChecksumIndexInput { main, digest }
  }
}

impl<T> crate::core::util::clone::TryClone for BufferedChecksumIndexInput<T>
where
  T: IndexInput,
{
  fn try_clone(&self) -> Result<Self>
  where
    Self: Sized,
  {
    Err(LuceneError::unsupported_operation(""))
  }
}

impl<T> IndexInput for BufferedChecksumIndexInput<T>
where
  T: IndexInput,
{
  type IndexInput = BufferedChecksumIndexInput<T>;

  fn get_file_pointer(&self) -> Result<usize> {
    self.main.get_file_pointer()
  }

  fn seek(&mut self, pos: usize) -> Result<()> {
    ChecksumIndexInput::seek(self, pos)
  }

  fn length(&self) -> Result<usize> {
    self.main.length()
  }

  type RandomAccessSlice = DummyIndexInput;

  fn random_access_slice(&self, _offset: usize, _length: usize) -> Result<Self::RandomAccessSlice> {
    Err(LuceneError::unsupported_operation(
      "BufferedChecksumIndexInput does not support random access slicing",
    ))
  }
}

impl<T: IndexInput> crate::core::util::close::CloseableRef for BufferedChecksumIndexInput<T> {
  fn close(&self) -> Result<()> {
    self.main.close()
  }
}

impl<T> DataInput for BufferedChecksumIndexInput<T>
where
  T: IndexInput,
{
  fn read_byte(&mut self) -> Result<u8> {
    let b = self.main.read_byte()?;
    self.digest.update(b);
    Ok(b)
  }

  fn get_bytes<'a>(&'a mut self, len: usize) -> Result<std::borrow::Cow<'a, [u8]>> {
    let bytes = self.main.get_bytes(len)?;
    self.digest.update_bytes(bytes.as_ref(), 0, len);
    Ok(bytes)
  }

  fn read_bytes(&mut self, b: &mut [u8], offset: usize, len: usize) -> Result<()> {
    self.main.read_bytes(b, offset, len)?;
    self.digest.update_bytes(b, offset, len);
    Ok(())
  }

  fn read_short(&mut self) -> Result<i16> {
    let value = self.main.read_short()?;
    self.digest.update_short(value);
    Ok(value)
  }

  fn read_int(&mut self) -> Result<i32> {
    let value = self.main.read_int()?;
    self.digest.update_int(value);
    Ok(value)
  }

  fn read_long(&mut self) -> Result<i64> {
    let value = self.main.read_long()?;
    self.digest.update_long(value);
    Ok(value)
  }

  fn read_longs(&mut self, dst: &mut [i64], offset: usize, len: usize) -> Result<()> {
    self.main.read_longs(dst, offset, len)?;
    self.digest.update_longs(dst, offset, len);
    Ok(())
  }

  fn read_group_vint(&mut self, dst: &mut [i32], offset: usize) -> Result<()> {
    GroupVIntUtil::read_group_vint_i32(self, dst, offset)
  }

  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    IndexInput::skip_bytes(self, num_bytes)
  }
}

impl<T> DataInputExt for BufferedChecksumIndexInput<T>
where
  T: IndexInput,
{
  crate::core::store::data_input_ext::impl_index_input_ext!();
}

impl<T> Display for BufferedChecksumIndexInput<T>
where
  T: Display,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "BufferedChecksumIndexInput({})", self.main)
  }
}

impl<T> ChecksumIndexInput for BufferedChecksumIndexInput<T>
where
  T: IndexInput,
{
  fn get_checksum(&mut self) -> i64 {
    self.digest.get_value()
  }

  fn skip_by_reading(&mut self, mut num_bytes: usize) -> Result<()> {
    while num_bytes >= SKIP_BUFFER_SIZE {
      self.get_bytes(SKIP_BUFFER_SIZE)?;
      num_bytes -= SKIP_BUFFER_SIZE;
    }
    if num_bytes > 0 {
      self.get_bytes(num_bytes)?;
    }
    Ok(())
  }
}
