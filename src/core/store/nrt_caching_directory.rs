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
use crate::core::store::IO_CONTEXT_DEFAULT;

use crate::core::index::index_reader::Identity;
use crate::core::store::byte_buffers_directory::{BBOutputToInput, BYTE_BUFFERS_DATA_OUTPUT};
use crate::core::store::directory::{Directory, DirectoryEnum2};
use crate::core::store::single_instance_lock_factory::SingleInstanceLockFactory;
use crate::core::store::{
  ByteBuffersDirectory, IOContext, IndexOutput, IndexOutputEnum2, NRTCachingIndexInput,
};
use crate::core::util::accountable::Accountable;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use crate::core::util::{HasIdentity, TryIntoInt};
#[cfg(test)]
use crate::test_framework::core::store::test_nrt_caching_directory::AssertCacheWriteNRTCachingDirectory;
use parking_lot::ReentrantMutex;
use std::collections::HashSet;
use std::fmt::{Display, Formatter};
use std::io::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

type CacheDirectory = ByteBuffersDirectory<SingleInstanceLockFactory>;

/// Caches small index segments in RAM over a delegate directory for near-real-time
/// search. Frequent reopens at a modest indexing rate can produce many tiny files.
/// Keeping them and their small merges in memory avoids unnecessary disk I/O.
///
/// Committing the index flushes cached files to the delegate and synchronizes them.
///
/// # Example
///
/// ```no_run
/// use rlucene::core::analysis::standard::standard_analyzer::StandardAnalyzer;
/// use rlucene::core::index::{index_writer::IndexWriter, index_writer_config::IndexWriterConfig};
/// use rlucene::core::store::{nio_fs_directory::NIOFSDirectory,
///     nrt_caching_directory::NRTCachingDirectory};
/// use rlucene::core::util::error::lucene_error::Result;
/// use std::sync::Arc;
///
/// fn main() -> Result<()> {
///     let fs_dir = NIOFSDirectory::new("/path/to/index")?;
///     let cached_fs_dir = Arc::new(NRTCachingDirectory::new(fs_dir, 5.0, 60.0));
///     let config = IndexWriterConfig::with_analyzer(StandardAnalyzer::new())?;
///     let writer = IndexWriter::new(cached_fs_dir, config)?;
///     writer.close()?;
///     Ok(())
/// }
/// ```
///
/// This caches flushes and merges estimated at up to 5 MiB when the total
/// including that estimate fits within 60 MiB. Larger writes go to the delegate.
/// Caching resumes as space becomes available.
///
/// This API is experimental.
pub struct NRTCachingDirectory<D> {
  closed: AtomicBool,

  /// Logical bytes accounted for by the cache. Open outputs do not reserve
  /// their estimated size here.
  cache_size: Arc<AtomicI64>,

  /// RAM-resident directory that updates `cache_size` when files are
  /// successfully closed.
  cache_directory: CacheDirectory,

  max_merge_size_bytes: i64,
  max_cached_bytes: i64,

  delegate: D,
  // Delegates may reenter this directory, so calls need a reentrant lock.
  lock: ReentrantMutex<()>,
  hook: NRTCachingDirectoryHook,
  id: Identity,
}

impl<D> NRTCachingDirectory<D> {
  /// Wraps `delegate`. Cache a write when its merge or flush estimate fits both
  /// `max_merge_size_mb` and the space remaining under `max_cached_mb`. Both
  /// limits are in MiB. Unestimated writes go to the delegate. The estimates
  /// are admission checks, so actual cache usage can exceed the target.
  pub fn new(delegate: D, max_merge_size_mb: f64, max_cached_mb: f64) -> Self {
    Self::with_hook(
      delegate,
      max_merge_size_mb,
      max_cached_mb,
      NRTCachingDirectoryHook::Default,
    )
  }

  #[cfg(test)]
  pub(crate) fn get_delegate_mut(&mut self) -> &mut D {
    &mut self.delegate
  }

  pub(crate) fn with_hook(
    delegate: D,
    max_merge_size_mb: f64,
    max_cached_mb: f64,
    hook: NRTCachingDirectoryHook,
  ) -> Self {
    let cache_size = Arc::new(AtomicI64::new(0));
    let cache_directory = ByteBuffersDirectory::with_output_strategy(
      SingleInstanceLockFactory::new(),
      BYTE_BUFFERS_DATA_OUTPUT,
      BBOutputToInput::NRTCachingDirectory(cache_size.clone()),
    );

    Self {
      closed: AtomicBool::new(false),
      cache_size,
      cache_directory,
      max_merge_size_bytes: (max_merge_size_mb * 1024.0 * 1024.0) as i64,
      max_cached_bytes: (max_cached_mb * 1024.0 * 1024.0) as i64,
      delegate,
      lock: ReentrantMutex::new(()),
      hook,
      id: Identity::new(),
    }
  }

  pub fn list_cached_files(&self) -> Result<Vec<String>> {
    self.cache_directory.list_all()
  }
}

impl<D> NRTCachingDirectory<D>
where
  D: Directory,
{
  /// An implementation hook can customize this logic. Returns `true` if this
  /// file should be written to the RAM-based cache first.
  pub(crate) fn do_cache_write(&self, name: &str, context: &IOContext) -> bool {
    self.hook.do_cache_write(self, name, context)
  }
}

impl<D> NRTCachingDirectory<D> {
  /// Tests for a name using `file_length`. Only missing-file errors mean `false`.
  /// Other errors propagate. A length can be available before the file is readable.
  pub(crate) fn slow_file_exists<T>(directory: &T, file_name: &str) -> Result<bool>
  where
    T: Directory + ?Sized,
  {
    match directory.file_length(file_name) {
      Ok(_) => Ok(true),
      Err(error) if matches!(error.kind(), LuceneErrorKind::NoSuchFile(_)) => Ok(false),
      Err(error) => match error.kind() {
        LuceneErrorKind::Io { source, .. } | LuceneErrorKind::IoWithPath { source, .. }
          if source.kind() == ErrorKind::NotFound =>
        {
          Ok(false)
        },
        _ => Err(error),
      },
    }
  }

  #[allow(dead_code)]
  fn is_cached_file(&self, file_name: &str) -> Result<bool> {
    self.cache_directory.file_exists(file_name)
  }
}

impl<D> NRTCachingDirectory<D>
where
  D: Directory,
{
  fn un_cache(&self, file_name: &str) -> Result<()> {
    // Hold the lock across copying, accounting and removal. Readers check
    // cache membership and open the selected input under the same lock.
    let _guard = self.lock.lock();
    if !self.cache_directory.file_exists(file_name)? {
      // The file may already be in the delegate or may have been deleted.
      return Ok(());
    }
    debug_assert!(
      !Self::slow_file_exists(&self.delegate, file_name)?,
      "fileName={file_name} exists both in cache and in delegate"
    );

    self.delegate.copy_from(
      &self.cache_directory,
      file_name,
      file_name,
      IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
    )?;
    let length: i64 = self.cache_directory.file_length(file_name)?.try_convert()?;
    self.cache_size.fetch_sub(length, Ordering::SeqCst);
    self.cache_directory.delete_file(file_name)
  }
}

impl<D> Display for NRTCachingDirectory<D>
where
  D: Display,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "NRTCachingDirectory({}; maxCacheMB={:?} maxMergeSizeMB={:?})",
      self.delegate,
      self.max_cached_bytes as f64 / 1024.0 / 1024.0,
      self.max_merge_size_bytes as f64 / 1024.0 / 1024.0
    )
  }
}

impl<D> HasIdentity for NRTCachingDirectory<D> {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl<D> Directory for NRTCachingDirectory<D>
where
  D: Directory,
{
  fn list_all(&self) -> Result<Vec<String>> {
    let (mut files, mut delegate_files) = {
      let _guard = self.lock.lock();
      let files = self.cache_directory.list_all()?;
      let delegate_files = self.delegate.list_all()?;
      (files, delegate_files)
    };
    if files.is_empty() {
      delegate_files.dedup();
      return Ok(delegate_files);
    }
    if delegate_files.is_empty() {
      files.dedup();
      return Ok(files);
    }

    // Directory::list_all returns names in UTF-8 order. Merge the two sorted runs.
    let mut combined = Vec::with_capacity(files.len() + delegate_files.len());
    let mut files = files.into_iter().peekable();
    let mut delegate_files = delegate_files.into_iter().peekable();
    while let (Some(cached), Some(delegate)) = (files.peek(), delegate_files.peek()) {
      combined.extend(if cached <= delegate {
        files.next()
      } else {
        delegate_files.next()
      });
    }
    combined.extend(files);
    combined.extend(delegate_files);
    combined.dedup();
    Ok(combined)
  }

  fn delete_file(&self, name: &str) -> Result<()> {
    let _guard = self.lock.lock();
    if self.cache_directory.file_exists(name)? {
      let size: i64 = self.cache_directory.file_length(name)?.try_convert()?;
      self.cache_directory.delete_file(name)?;
      let new_size = self
        .cache_size
        .fetch_sub(size, Ordering::SeqCst)
        .wrapping_sub(size);
      debug_assert!(new_size >= 0);
      Ok(())
    } else {
      self.delegate.delete_file(name)
    }
  }

  fn file_length(&self, name: &str) -> Result<usize> {
    let _guard = self.lock.lock();
    if self.cache_directory.file_exists(name)? {
      self.cache_directory.file_length(name)
    } else {
      self.delegate.file_length(name)
    }
  }

  type IndexOutput = IndexOutputEnum2<<CacheDirectory as Directory>::IndexOutput, D::IndexOutput>;

  fn create_output(&self, name: &str, context: &IOContext) -> Result<Self::IndexOutput> {
    if self.do_cache_write(name, context) {
      Ok(IndexOutputEnum2::A(
        self.cache_directory.create_output(name, context)?,
      ))
    } else {
      Ok(IndexOutputEnum2::B(
        self.delegate.create_output(name, context)?,
      ))
    }
  }

  fn sync(&self, file_names: &[String]) -> Result<()> {
    for file_name in file_names {
      self.un_cache(file_name)?;
    }
    self.delegate.sync(file_names)
  }

  fn sync_metadata(&self) -> Result<()> {
    self.delegate.sync_metadata()
  }

  fn rename(&self, source: &str, dest: &str) -> Result<()> {
    self.un_cache(source)?;
    if self.cache_directory.file_exists(dest)? {
      return Err(LuceneError::illegal_argument(format!(
        "target file {dest} already exists"
      )));
    }
    self.delegate.rename(source, dest)
  }

  type IndexInput = NRTCachingIndexInput<D::IndexInput>;

  fn open_input(&self, name: &str, context: &IOContext) -> Result<Self::IndexInput> {
    let _guard = self.lock.lock();
    if self.cache_directory.file_exists(name)? {
      Ok(NRTCachingIndexInput::A(
        self.cache_directory.open_input(name, context)?,
      ))
    } else {
      Ok(NRTCachingIndexInput::B(
        self.delegate.open_input(name, context)?,
      ))
    }
  }

  /// Creates a temporary file on the selected side and checks the name against
  /// the other directory. Retry collisions and clean up rejected candidates.
  fn create_temp_output(
    &self,
    prefix: &str,
    suffix: &str,
    context: &IOContext,
  ) -> Result<Self::IndexOutput> {
    let mut to_delete = HashSet::new();

    // A long run of name collisions can leave many temporary files to clean up.
    let mut success = false;

    let (first, second) = if self.do_cache_write(prefix, context) {
      (
        DirectoryEnum2::A(&self.cache_directory),
        DirectoryEnum2::B(&self.delegate),
      )
    } else {
      (
        DirectoryEnum2::B(&self.delegate),
        DirectoryEnum2::A(&self.cache_directory),
      )
    };

    // If this first creation fails, cleanup has no output to close and
    // deletes an empty set, so there is no cleanup to perform.
    let mut out = first.create_temp_output(prefix, suffix, context)?;
    let body_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      loop {
        let name = out.get_name();
        to_delete.insert(name.to_string());
        if Self::slow_file_exists(&second, name)? {
          out.close()?;
          out = first.create_temp_output(prefix, suffix, context)?;
        } else {
          to_delete.remove(name);
          success = true;
          break;
        }
      }
      Ok(())
    }));

    if success {
      IOUtils::delete_files(&first, to_delete.iter().map(Some))?;
    } else {
      IOUtils::close_while_handling_exception(&mut out);
      IOUtils::delete_files_ignoring_exceptions(&first, &to_delete);
    }

    unwrap_caught_result!(body_result)?;
    Ok(out)
  }

  type Lock = D::Lock;

  fn obtain_lock(&self, name: &str) -> Result<Self::Lock> {
    self.delegate.obtain_lock(name)
  }

  fn get_pending_deletions(&self) -> Result<HashSet<String>> {
    self.delegate.get_pending_deletions()
  }

  #[cfg(test)]
  fn is_fs_directory(&self) -> bool {
    self.delegate.is_fs_directory()
  }

  fn ensure_open(&self) -> Result<()> {
    self.delegate.ensure_open()
  }
}

impl<D> CloseableRef for NRTCachingDirectory<D>
where
  D: Directory,
{
  /// On the first close, copy remaining cached files to the delegate. Attempt
  /// to close both directories even if that copy fails. Unlike explicit `sync`,
  /// this path does not ask the delegate to synchronize the copied files.
  fn close(&self) -> Result<()> {
    // Technically IndexWriter should already have synced all files, but do this
    // defensively and for applications that create outputs directly.
    IOUtils::close_with(0..3, |operation| match operation {
      0 => {
        if !self.closed.swap(true, Ordering::SeqCst) {
          for file_name in self.cache_directory.list_all()? {
            self.un_cache(&file_name)?;
          }
        }
        Ok(())
      },
      1 => self.cache_directory.close(),
      _ => self.delegate.close(),
    })
  }
}

impl<D> Accountable for NRTCachingDirectory<D> {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(self.cache_size.load(Ordering::SeqCst))
  }
}

pub(crate) trait NRTCachingDirectoryBase {
  fn do_cache_write<D>(
    &self,
    directory: &NRTCachingDirectory<D>,
    name: &str,
    context: &IOContext,
  ) -> bool
  where
    D: Directory;
}

pub(crate) struct NRTCachingDirectoryDefaults;

impl NRTCachingDirectoryDefaults {
  pub(crate) fn do_cache_write<D>(
    directory: &NRTCachingDirectory<D>,
    _name: &str,
    context: &IOContext,
  ) -> bool
  where
    D: Directory,
  {
    let bytes = if let Some(merge_info) = context.get_merge_info() {
      merge_info.get_estimated_merge_bytes()
    } else if let Some(flush_info) = context.get_flush_info() {
      flush_info.get_estimated_segment_size()
    } else {
      return false;
    };

    // Prefer a merge estimate when present. Both limits are inclusive.
    // The cache-size check does not reserve space for this output.
    bytes <= directory.max_merge_size_bytes
      && bytes.wrapping_add(directory.cache_size.load(Ordering::SeqCst))
        <= directory.max_cached_bytes
  }
}

pub(crate) enum NRTCachingDirectoryHook {
  Default,
  #[cfg(test)]
  AssertCacheWrite(AssertCacheWriteNRTCachingDirectory),
}

impl NRTCachingDirectoryBase for NRTCachingDirectoryHook {
  fn do_cache_write<D>(
    &self,
    directory: &NRTCachingDirectory<D>,
    name: &str,
    context: &IOContext,
  ) -> bool
  where
    D: Directory,
  {
    match self {
      Self::Default => NRTCachingDirectoryDefaults::do_cache_write(directory, name, context),
      #[cfg(test)]
      Self::AssertCacheWrite(hook) => hook.do_cache_write(directory, name, context),
    }
  }
}
