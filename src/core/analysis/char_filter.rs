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
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::util::error::lucene_error::Result;
/// A chainable [`Reader`] that filters characters and corrects offsets.
/// [Tokenizers](super::tokenizer::Tokenizer) automatically use
/// [`Self::correct_offset`] when the input is a character filter.
///
/// Wrap a reader, which may itself be a character filter. Implement
/// [`Reader::read_range`] to transform the input and [`Self::correct`] to
/// map offsets back to it. Implementations can also specialize convenience
/// methods such as [`Reader::read`] and [`Reader::read_buf`] for efficiency.
/// See the [analysis module](crate::core::analysis) for examples of how to
/// integrate character filters with analyzers.
pub trait CharFilter<R: Reader = ReaderEnum>: Reader {
  /// The underlying character-input stream.
  fn get_reader(&self) -> &R;
  /// Borrows the wrapped reader for reading or closing.
  fn get_reader_mut(&mut self) -> &mut R;
  /// Closes the underlying input stream.
  /// Custom close implementations must also close the wrapped reader.
  fn close(&mut self) -> Result<()> {
    self.get_reader_mut().close()
  }
  /// Implement this method to correct the current offset.
  /// Returns the corresponding offset in this filter's input.
  fn correct(&self, current_off: i32) -> i32;
  /// Passes the corrected offset through any upstream character filters.
  fn correct_offset(&self, current_off: i32) -> i32 {
    let corrected = self.correct(current_off);
    let base_reader = self.get_reader();
    base_reader.correct_input_offset(corrected)
  }
}
