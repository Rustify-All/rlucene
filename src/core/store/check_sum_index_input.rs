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
use crate::core::store::index_input::IndexInput;
use crate::core::util::error::lucene_error::{LuceneError, Result};

pub(crate) const SKIP_BUFFER_SIZE: usize = 1024;
/// An [`IndexInput`] that updates a checksum as bytes are read. Retrieve the
/// current value with [`Self::get_checksum`].
pub trait ChecksumIndexInput: IndexInput {
  /// Returns the current checksum value.
  fn get_checksum(&mut self) -> i64;
  /// Seeks by reading the intervening bytes to update the checksum. Seeking
  /// to the current position consumes nothing. A backward seek returns an error.
  fn seek(&mut self, pos: usize) -> Result<()> {
    let cur_fp = self.get_file_pointer()?;
    if pos < cur_fp {
      return Err(LuceneError::illegal_state(format!(
        "cannot seek backwards (pos= {pos}  getFilePointer()= {cur_fp})"
      )));
    }
    self.skip_by_reading(pos - cur_fp)
  }
  /// Skips over `num_bytes` bytes.
  /// The behavior of this method is equivalent to reading the same number of
  /// bytes into a buffer and discarding its content.
  /// Only forward skips are supported.
  fn skip_by_reading(&mut self, num_bytes: usize) -> Result<()> {
    // A skip must read every byte to update the checksum. Keep this buffer local
    // so that simultaneous skips on different inputs cannot overwrite each
    // other's bytes and corrupt the checksum (LUCENE-5583).
    let mut skip_buffer = [0u8; SKIP_BUFFER_SIZE];
    let mut skipped = 0;
    while skipped < num_bytes {
      let step = SKIP_BUFFER_SIZE.min(num_bytes - skipped);
      self.read_bytes_with_buffer(&mut skip_buffer, 0, step, false)?;
      skipped += step;
    }
    Ok(())
  }
}
