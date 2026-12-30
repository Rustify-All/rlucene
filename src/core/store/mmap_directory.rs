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
use std::fmt::{Debug, Display, Formatter};
use std::path::{Path, PathBuf};

use crate::core::store::fs_directory::FSDirectory;
use crate::core::store::fs_directory_base::FSDirectoryBase;
use crate::core::store::lock_factory::LockFactory;
use crate::core::store::memory_segment_index_input::MemorySegmentIndexInput;
use crate::core::store::native_fs_lock_factory::NativeFSLockFactory;
use crate::core::store::{IOContext, ReadAdvice, fs_lock_factory};
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Default maximum mmap chunk size: 16 GiB on 64-bit targets and 256 MiB otherwise.
#[cfg(target_pointer_width = "64")]
pub const DEFAULT_MAX_CHUNK_SIZE: u64 = 1u64 << 34;
/// Default maximum mmap chunk size: 16 GiB on 64-bit targets and 256 MiB otherwise.
#[cfg(not(target_pointer_width = "64"))]
pub const DEFAULT_MAX_CHUNK_SIZE: u64 = 1u64 << 28;

/// Predicate used by [`MMapPreload::Custom`] to decide whether a file should
/// be preloaded.
pub type MMapPreloadPredicate = dyn Fn(&str, &IOContext) -> bool + Send + Sync;

/// Selects files whose mappings should be touched when opened. The OS may
/// evict their pages later.
pub enum MMapPreload {
  /// Touch every file’s mappings at open time.
  AllFiles,
  /// Skip explicit preloading, including for `RandomPreload` advice.
  NoFiles,
  /// Preload files whose [`IOContext`] uses [`ReadAdvice::RandomPreload`].
  BasedOnLoadIOContext,
  /// Use a custom predicate whose first argument is the file name and second
  /// argument is the [`IOContext`] used to open the file.
  Custom(Box<MMapPreloadPredicate>),
}

impl Debug for MMapPreload {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::AllFiles => f.write_str("AllFiles"),
      Self::NoFiles => f.write_str("NoFiles"),
      Self::BasedOnLoadIOContext => f.write_str("BasedOnLoadIOContext"),
      Self::Custom(_) => f.write_str("Custom"),
    }
  }
}

impl MMapPreload {
  /// Creates a custom preload predicate.
  pub fn custom<F>(preload: F) -> Self
  where
    F: Fn(&str, &IOContext) -> bool + Send + Sync + 'static,
  {
    Self::Custom(Box::new(preload))
  }

  fn test(&self, filename: &str, context: &IOContext) -> bool {
    match self {
      Self::AllFiles => true,
      Self::NoFiles => false,
      Self::BasedOnLoadIOContext => *context.get_read_advice() == ReadAdvice::RandomPreload,
      Self::Custom(preload) => preload(filename, context),
    }
  }
}

/// An [`FSDirectory`] backend that maps files into memory for reads and uses
/// the directory's buffered filesystem output for writes.
///
/// Each mapping consumes virtual address space equal to the mapped file range.
/// Make sure the index fits, especially on 32-bit targets. If mapping fails
/// because the address space is fragmented, reduce the maximum chunk size.
/// Mappings remain valid while any input, clone or slice owns them.
///
/// [`Self::set_preload`] can improve search performance with a cold page cache
/// at the cost of slower index opening. On supported systems the backend can
/// also use `madvise` to tell the kernel how a file is likely to be read.
///
/// Use a separate application lock for external synchronization to avoid
/// deadlocks with directory operations.
///
/// See [Lucene's overview of memory mapping](https://blog.thetaphi.de/2012/07/use-lucenes-mmapdirectory-on-64bit.html).
pub struct MMapDirectory {
  preload: MMapPreload,
  chunk_size_power: u32,
}

impl Default for MMapDirectory {
  fn default() -> Self {
    Self {
      preload: MMapPreload::NoFiles,
      chunk_size_power: DEFAULT_MAX_CHUNK_SIZE.trailing_zeros(),
    }
  }
}

impl MMapDirectory {
  /// Configures all files to be preloaded upon opening them.
  pub const ALL_FILES: MMapPreload = MMapPreload::AllFiles;
  /// Configures no files to be preloaded upon opening them.
  pub const NO_FILES: MMapPreload = MMapPreload::NoFiles;
  /// Configures files to be preloaded when they use
  /// [`ReadAdvice::RandomPreload`].
  pub const BASED_ON_LOAD_IO_CONTEXT: MMapPreload = MMapPreload::BasedOnLoadIOContext;

  /// Creates a new mmap-backed [`FSDirectory`] for the named location using
  /// the default lock factory.
  ///
  /// The directory is created at the named location if it does not yet exist.
  /// Propagates filesystem errors. Uses [`DEFAULT_MAX_CHUNK_SIZE`].
  pub fn new<P>(directory: P) -> Result<FSDirectory<NativeFSLockFactory, Self>>
  where
    P: Into<PathBuf>,
  {
    Self::with_lock_factory(directory, fs_lock_factory::get_default())
  }

  /// Creates a new mmap-backed [`FSDirectory`] for the named location using
  /// the provided lock factory.
  ///
  /// The directory is created at the named location if it does not yet exist.
  /// Propagates filesystem errors. Uses [`DEFAULT_MAX_CHUNK_SIZE`].
  pub fn with_lock_factory<D, P>(directory: P, lock_factory: D) -> Result<FSDirectory<D, Self>>
  where
    D: LockFactory,
    P: Into<PathBuf>,
  {
    Self::with_lock_factory_and_max_chunk_size(directory, lock_factory, DEFAULT_MAX_CHUNK_SIZE)
  }

  /// Creates a new mmap-backed [`FSDirectory`] for the named location using
  /// the default lock factory and the provided maximum mmap chunk size.
  ///
  /// The chunk size is rounded down to a power of two.
  /// See [`Self::with_lock_factory_and_max_chunk_size`] for sizing and errors.
  pub fn with_max_chunk_size<P>(
    directory: P,
    max_chunk_size: u64,
  ) -> Result<FSDirectory<NativeFSLockFactory, Self>>
  where
    P: Into<PathBuf>,
  {
    Self::with_lock_factory_and_max_chunk_size(
      directory,
      fs_lock_factory::get_default(),
      max_chunk_size,
    )
  }

  /// Creates a new mmap-backed [`FSDirectory`] for the named location,
  /// specifying both the lock factory and the maximum mmap chunk size.
  ///
  /// Creates the directory if needed. `max_chunk_size` limits each mapping in bytes
  /// and is rounded down to a power of two. See [`DEFAULT_MAX_CHUNK_SIZE`].
  ///
  /// On 32-bit targets a smaller chunk can fit a fragmented address space, at the
  /// cost of resolving the chunk more often when seeking. With ample address
  /// space, larger chunks such as 1 GiB or more reduce the number of mappings
  /// for large indexes but require larger contiguous address ranges.
  ///
  /// Returns `IllegalArgument` for a zero chunk size and propagates filesystem errors.
  pub fn with_lock_factory_and_max_chunk_size<D, P>(
    directory: P,
    lock_factory: D,
    max_chunk_size: u64,
  ) -> Result<FSDirectory<D, Self>>
  where
    D: LockFactory,
    P: Into<PathBuf>,
  {
    let mut directory = FSDirectory::with_lock_factory(directory, lock_factory, Self::default())?;
    directory.sub_fs_directory.chunk_size_power = Self::chunk_size_power(max_chunk_size)?;
    Ok(directory)
  }

  /// Configures which files to preload in physical memory upon opening.
  ///
  /// The default is [`MMapPreload::NoFiles`]. The behavior is best effort and
  /// operating-system dependent.
  /// Choose [`Self::ALL_FILES`], [`Self::NO_FILES`] or a policy that considers
  /// the file name and the [`IOContext`] supplied when opening it.
  pub fn set_preload(&mut self, preload: MMapPreload) {
    self.preload = preload;
  }

  /// Returns the current mmap chunk size.
  pub fn get_max_chunk_size(&self) -> u64 {
    1u64 << self.chunk_size_power
  }

  /// Reports `true` on Linux and macOS. This is a compile-time platform check,
  /// not a probe of the kernel or the current mapping.
  pub fn supports_madvise() -> bool {
    cfg!(any(target_os = "linux", target_os = "macos"))
  }

  fn chunk_size_power(max_chunk_size: u64) -> Result<u32> {
    if max_chunk_size == 0 {
      return Err(LuceneError::illegal_argument(
        "Maximum chunk size for mmap must be >0",
      ));
    }
    let chunk_size_power = u64::BITS - 1 - max_chunk_size.leading_zeros();
    debug_assert!((1u64 << chunk_size_power) <= max_chunk_size);
    debug_assert!((1u64 << chunk_size_power) > (max_chunk_size / 2));
    Ok(chunk_size_power)
  }
}

impl Display for MMapDirectory {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "MMapDirectory")
  }
}

impl FSDirectoryBase for MMapDirectory {
  type Output = MemorySegmentIndexInput;

  /// Joins `name` to the directory path and evaluates the preload policy with
  /// the file name and context. Opens a mapped input using the configured chunk
  /// size and the context’s read advice.
  fn open_input(&self, name: &str, context: &IOContext, path: &Path) -> Result<Self::Output> {
    let file_path = path.join(name);
    let preload = self.preload.test(name, context);
    MemorySegmentIndexInput::new(
      format!("MemorySegmentIndexInput(path=\"{}\")", file_path.display()),
      &file_path,
      *context.get_read_advice(),
      self.chunk_size_power,
      preload,
    )
  }
}

impl<D> FSDirectory<D, MMapDirectory>
where
  D: LockFactory,
{
  /// Configures which files to preload in physical memory upon opening.
  pub fn set_preload(&mut self, preload: MMapPreload) {
    self.sub_fs_directory.set_preload(preload);
  }

  /// Returns the current mmap chunk size.
  pub fn get_max_chunk_size(&self) -> u64 {
    self.sub_fs_directory.get_max_chunk_size()
  }
}
