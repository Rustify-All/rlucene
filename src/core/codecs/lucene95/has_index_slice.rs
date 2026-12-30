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
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Gives vector quantizers access to the bytes backing vector values.
/// Implementations can delegate both operations to an index input slice
/// without handing out the input itself. The defaults return an unsupported
/// operation error for values without a readable slice.
pub trait HasIndexSlice {
  /// Positions the input at a byte offset relative to the start of the slice.
  fn seek(&self, _pos: usize) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
  /// Reads the requested byte count into the destination at the given offset.
  fn read_bytes(&self, _b: &mut [u8], _offset: usize, _len: usize) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }
}
