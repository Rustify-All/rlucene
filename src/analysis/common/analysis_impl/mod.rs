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
pub mod boost;
pub mod charfilter;
pub mod cjk;
pub mod classic;
pub mod commongrams;
pub mod core;
pub mod email;
pub mod en;
pub mod fr;
pub mod minhash;
pub mod miscellaneous;
pub mod ngram;
pub mod path;
pub mod pattern;
pub mod payloads;
pub mod query;
pub mod reverse;
pub mod shingle;
pub mod sinks;
pub mod synonym;
pub mod util;

use crate::core::store::DataOutput;
use crate::core::store::dummy::dummy_index_output::DummyIndexOutput;
use crate::core::util::accountable::Accountable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::fst_compiler::DataOutputEnum;
use crate::core::util::fst_impl::fst_reader::FstReader;
use crate::core::util::fst_impl::reverse_bytes_reader::ReverseBytesReader;
use std::rc::Rc;
use std::sync::Arc;

/// Frozen bytes of an in-memory FST. Filters share the allocation and get independent reverse
/// readers so one stream can seek without disturbing another.
pub struct SharedBytes(Arc<Vec<u8>>);

impl SharedBytes {
  /// Takes the contiguous buffer of a finished in-memory compiler. Other output modes cannot
  /// supply a shareable byte vector.
  fn from_output(output: DataOutputEnum<DummyIndexOutput>) -> Result<Self> {
    let DataOutputEnum::ReadWriter(output) = output else {
      return Err(LuceneError::illegal_state("expected an in-memory FST"));
    };
    let bytes = output
      .byte_buffer
      .ok_or_else(|| LuceneError::illegal_state("expected a contiguous FST"))?;
    // Move the vector out of the compiler's local `Rc` when possible. If another owner remains,
    // copy it once before sharing it across threads.
    Ok(Self(Arc::new(Rc::unwrap_or_clone(bytes))))
  }
}

impl Accountable for SharedBytes {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(self.0.capacity() as i64)
  }
}

impl FstReader for SharedBytes {
  type FstBytesReader = ReverseBytesReader<Arc<Vec<u8>>>;
  fn get_reverse_bytes_reader(&self) -> Result<Self::FstBytesReader> {
    Ok(ReverseBytesReader::new(Arc::clone(&self.0)))
  }
  fn write_to<D: DataOutput>(&self, out: &mut D) -> Result<()> {
    out.write_bytes_with_len(&self.0, self.0.len())
  }
}
