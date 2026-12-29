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
#[cfg(unix)]
use std::io;

#[cfg(unix)]
use memmap2::{Advice, Mmap};

#[cfg(unix)]
use crate::core::store::ReadAdvice;

/// Native page size, residency checks and access hints for Unix memory mappings.
#[cfg(unix)]
pub trait NativeAccess {
  fn map_read_advice(&self, read_advice: &ReadAdvice) -> Option<Advice>;

  /// Applies the access pattern in `read_advice` to `segment` with `madvise`.
  fn madvise(&self, segment: &Mmap, read_advice: &ReadAdvice) -> io::Result<()>;

  /// Requests the pages of `segment` in advance with `MADV_WILLNEED`.
  fn madvise_will_need(&self, segment: &Mmap) -> io::Result<()>;

  /// Checks whether every page in the requested range is resident.
  fn is_loaded(&self, segment: &Mmap, offset: usize, length: usize) -> io::Result<bool>;

  /// Returns the native page size in bytes.
  fn get_page_size(&self) -> usize;
}
