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
use crate::core::index::index_reader::Identity;
use crate::core::store::base_directory::{BaseDirectory, BaseDirectoryBase};
use crate::core::store::directory::{Directory, get_temp_file_name};
use crate::core::store::fs_directory_base::{FSDirectoryBase, FSDirectoryBaseEnum};
use crate::core::store::lock_factory::{LockFactory, LockFactoryEnum};
#[cfg(target_pointer_width = "64")]
use crate::core::store::mmap_directory::MMapDirectory;
#[cfg(not(target_pointer_width = "64"))]
use crate::core::store::nio_fs_directory::NIOFSDirectory;
use crate::core::store::{
  IOContext, NativeFSLockFactory, OutputStreamIndexOutput, fs_lock_factory,
};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{HasIdentity, IOUtils};
use parking_lot::Mutex;
use std::collections::HashSet;
use std::fmt::{Display, Formatter};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::atomic::{AtomicU32, AtomicU64};
use std::{fs, io};

/// A [`Directory`] that stores index files on the filesystem.
///
/// Choose a read backend to suit the index and platform.
///
/// - The [`MMapDirectory` backend](crate::core::store::mmap_directory::MMapDirectory)
///   maps files into memory. It works well when the process has plenty of virtual
///   address space relative to the size of the index, typically on 64-bit targets.
/// - The [`NIOFSDirectory` backend](crate::core::store::nio_fs_directory::NIOFSDirectory)
///   uses positional reads, allowing concurrent readers of one file to keep
///   independent positions.
///
/// [`NativeFSLockFactory`] provides the default locking mechanism. Use
/// [`Self::with_lock_factory`] to supply another [`LockFactory`].
pub struct FSDirectory<D, T>
where
  D: LockFactory,
  T: FSDirectoryBase,
{
  /// Directory path used to locate the index files and obtain locks.
  pub(crate) directory: PathBuf,
  /// Names hidden from readers while deletion is pending.
  pending_deletes: Mutex<HashSet<String>>,
  ops_since_last_delete: AtomicU32,
  /// Used to generate temp file names in
  /// [`Directory::create_temp_output`].
  next_temp_file_counter: AtomicU64,
  pub(crate) sub_fs_directory: T,
  base: BaseDirectoryBase<D>,
  id: Identity,
}

pub type FSDirectories = FSDirectory<LockFactoryEnum, FSDirectoryBaseEnum>;

impl<D, T> FSDirectory<D, T>
where
  D: LockFactory,
  T: FSDirectoryBase,
{
  /// Opens `directory` with the supplied lock factory and read backend. Creates
  /// the final directory if needed. Its parent must already exist. Filesystem
  /// errors propagate.
  ///
  /// The path is stored as given. Keep it stable for the lifetime of the index.
  /// Before retargeting a symlink, close all writers and construct a new directory
  /// for the new target so file operations and locks stay together.
  pub fn with_lock_factory<P>(
    directory: P,
    lock_factory: D,
    sub_fs_directory: T,
  ) -> Result<FSDirectory<D, T>>
  where
    P: Into<PathBuf>,
  {
    let directory = directory.into();
    // Skip creation for existing directories, which may be read-only.
    if !directory.is_dir() {
      fs::create_dir(&directory)?;
    }
    let base = BaseDirectoryBase::new(lock_factory);
    Ok(FSDirectory {
      directory,
      pending_deletes: Mutex::new(HashSet::new()),
      ops_since_last_delete: AtomicU32::new(0),
      next_temp_file_counter: AtomicU64::new(0),
      sub_fs_directory,
      base,
      id: Identity::new(),
    })
  }

  /// Collects files and subdirectories in filesystem order, except names in
  /// `skip_names`. Converts names to strings with lossy replacement of invalid
  /// text. The public listing sorts the result. Errors opening or iterating
  /// over the directory propagate.
  fn list_all(dir: &Path, skip_names: Option<&HashSet<String>>) -> Result<Vec<String>> {
    let mut entries = Vec::new();

    for entry in dir.read_dir()? {
      let entry = entry?;
      let name = entry
        .file_name()
        .into_string()
        .unwrap_or_else(|name| name.to_string_lossy().into_owned());

      if let Some(skip) = &skip_names
        && skip.contains(&name)
      {
        continue;
      }

      entries.push(name);
    }

    Ok(entries)
  }
  /// Periodically retries pending deletions. Waiting for roughly one operation
  /// per pending name avoids quadratic retry work when many files remain open.
  pub fn maybe_delete_pending_files(
    directory: &Path,
    pending_deletes: &mut HashSet<String>,
    ops_since_last_delete: &AtomicU32,
  ) -> Result<()> {
    if !pending_deletes.is_empty() {
      // Space retries in proportion to the pending set so repeated failures do not make a
      // sequence of deletions quadratic.
      let count = ops_since_last_delete.fetch_add(1, SeqCst) + 1;

      if count as usize >= pending_deletes.len() {
        ops_since_last_delete.fetch_sub(count, SeqCst);
        Self::delete_pending_files(directory, pending_deletes)?;
      }
    }
    Ok(())
  }

  /// Ensure that the given file is synchronized to the storage device.
  ///
  /// # Arguments
  ///
  /// * `name` - The name of the file to sync.
  ///
  /// # Errors
  ///
  /// Returns a [`LuceneError`] if the file cannot be found or synchronized.
  pub fn fsync(&self, name: &str) -> Result<()> {
    IOUtils::fsync(&self.directory.join(name), false)
  }

  /// Retries deletions deferred after an earlier failure, such as a file still
  /// held open on Windows.
  pub fn delete_pending_files(
    directory: &Path,
    pending_deletes: &mut HashSet<String>,
  ) -> Result<()> {
    if !pending_deletes.is_empty() {
      // TODO: Consider retrying as soon as filesystem inputs close.
      // Snapshot the names since private_delete_file mutates the set.
      let files_to_delete: Vec<String> = pending_deletes.iter().cloned().collect();

      for name in files_to_delete {
        Self::private_delete_file(directory, &name, true, pending_deletes)?;
      }
    }
    Ok(())
  }

  fn private_delete_file(
    directory: &Path,
    name: &str,
    is_pending_delete: bool,
    pending_deletes: &mut HashSet<String>,
  ) -> Result<()> {
    let file_path = directory.join(name);
    match fs::remove_file(&file_path) {
      Ok(_) => {
        pending_deletes.remove(name);
        Ok(())
      },
      Err(e) if e.kind() == io::ErrorKind::NotFound => {
        // Remove stale pending state. A missing file is an error on a first
        // attempt and also on retries outside Windows.
        pending_deletes.remove(name);

        if is_pending_delete && cfg!(windows) {
          // On Windows an initial access-denied error can leave deletion pending.
          // A retry may then report NotFound even if the first attempt succeeded
          // (LUCENE-6684). Treat the file as gone.
          Ok(())
        } else {
          Err(LuceneError::io_with_path(
            file_path.to_string_lossy().into_owned(),
            e,
          ))
        }
      },
      Err(_e) => {
        // Defer every other removal error. Open handles on Windows and some
        // network mounts can prevent deletion temporarily. Keep the name hidden
        // and retry later.
        // TODO: Distinguish transient sharing errors from permanent failures.

        pending_deletes.reserve(1);
        if !pending_deletes.contains(name) {
          pending_deletes.insert(name.to_string());
        }
        Ok(())
      },
    }
  }
  fn ensure_can_read(&self, name: &str) -> Result<()> {
    let pending_deletes = self.pending_deletes.lock();
    if pending_deletes.contains(name) {
      return Err(LuceneError::not_such_file(format!(
        "file \"{name}\" is pending delete and cannot be opened for read"
      )));
    }
    Ok(())
  }
}

impl FSDirectory<LockFactoryEnum, FSDirectoryBaseEnum> {
  /// Opens or creates a directory for internal tools and tests, using native locks.
  /// Selects memory mapping on 64-bit targets and positional reads elsewhere.
  ///
  /// This choice can change. Public callers should construct their preferred
  /// backend directly to keep the concrete input type and avoid dispatch through
  /// an enum on reads.
  pub(crate) fn open<P>(directory: P) -> Result<FSDirectories>
  where
    P: Into<PathBuf>,
  {
    Self::open_with_lock(directory, fs_lock_factory::get_default())
  }

  /// Like [`FSDirectory::open`], with a custom lock factory. Use the concrete
  /// backend's `with_lock_factory` constructor to retain its input type.
  pub(crate) fn open_with_lock<L, P>(directory: P, lock_factory: L) -> Result<FSDirectories>
  where
    L: Into<LockFactoryEnum>,
    P: Into<PathBuf>,
  {
    #[cfg(target_pointer_width = "64")]
    let sub_fs_directory = FSDirectoryBaseEnum::MMap(MMapDirectory::default());
    #[cfg(not(target_pointer_width = "64"))]
    let sub_fs_directory = FSDirectoryBaseEnum::NIO(NIOFSDirectory);

    Self::with_lock_factory(directory, lock_factory.into(), sub_fs_directory)
  }
}

impl<T> FSDirectory<NativeFSLockFactory, T>
where
  T: FSDirectoryBase,
{
  /// Opens `directory` with the supplied read backend and native filesystem locks.
  /// Creates it if absent. See [`Self::with_lock_factory`] for path and error handling.
  pub fn new<P>(directory: P, sub_fs_directory: T) -> Result<FSDirectory<NativeFSLockFactory, T>>
  where
    P: Into<PathBuf>,
  {
    Self::with_lock_factory(directory, NativeFSLockFactory::new(), sub_fs_directory)
  }
}

impl<D, T> HasIdentity for FSDirectory<D, T>
where
  D: LockFactory,
  T: FSDirectoryBase,
{
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl<D, T> Directory for FSDirectory<D, T>
where
  D: LockFactory,
  T: FSDirectoryBase,
{
  fn list_all(&self) -> Result<Vec<String>> {
    self.ensure_open()?;
    let mut entries = {
      let pending_deletes = self.pending_deletes.lock();
      Self::list_all(&self.directory, Some(&pending_deletes))?
    };
    // Hide filesystem-specific enumeration order, as required by Directory::list_all.
    entries.sort_unstable();
    Ok(entries)
  }

  fn delete_file(&self, name: &str) -> Result<()> {
    let mut pending_deletes = self.pending_deletes.lock();
    if pending_deletes.contains(name) {
      return Err(LuceneError::not_such_file(format!(
        "file \"{name}\" is already pending delete"
      )));
    }

    Self::private_delete_file(&self.directory, name, false, &mut pending_deletes)?;

    Self::maybe_delete_pending_files(
      &self.directory,
      &mut pending_deletes,
      &self.ops_since_last_delete,
    )?;

    Ok(())
  }

  fn file_length(&self, name: &str) -> Result<usize> {
    self.ensure_open()?;
    if self.pending_deletes.lock().contains(name) {
      return Err(LuceneError::not_such_file(format!(
        "file \"{name}\" is pending delete"
      )));
    }

    let file_path = self.directory.join(name);
    let metadata = fs::metadata(&file_path)
      .map_err(|e| LuceneError::io_with_path(file_path.to_string_lossy().into_owned(), e))?;
    let length = metadata.len();
    Ok(length as usize)
  }
  fn create_output(&self, name: &str, _context: &IOContext) -> Result<Self::IndexOutput> {
    self.ensure_open()?;
    let mut pending_deletes = self.pending_deletes.lock();
    Self::maybe_delete_pending_files(
      &self.directory,
      &mut pending_deletes,
      &self.ops_since_last_delete,
    )?;

    // Reuse a pending name only after a best-effort attempt to delete the old file.
    if pending_deletes.remove(name) {
      Self::private_delete_file(&self.directory, name, true, &mut pending_deletes)?;
      // A deferred failure can reinsert the name. Clear it again and let
      // exclusive creation fail if the old file still exists.
      pending_deletes.remove(name);
    }
    drop(pending_deletes);

    let file_path = self.directory.join(name);
    let file = File::options()
      .write(true)
      .create_new(true)
      .open(&file_path)
      .map_err(|err| LuceneError::io_with_path(file_path.to_string_lossy().into_owned(), err))?;

    OutputStreamIndexOutput::new(
      format!("FSIndexOutput(path=\"{}\")", file_path.display()),
      name,
      file,
      CHUNK_SIZE,
    )
  }

  type IndexOutput = OutputStreamIndexOutput<File>;
  fn create_temp_output(
    &self,
    prefix: &str,
    suffix: &str,
    _context: &IOContext,
  ) -> Result<Self::IndexOutput> {
    self.ensure_open()?;
    Self::maybe_delete_pending_files(
      &self.directory,
      &mut self.pending_deletes.lock(),
      &self.ops_since_last_delete,
    )?;

    loop {
      let counter = self.next_temp_file_counter.fetch_add(1, SeqCst);
      let name = get_temp_file_name(prefix, suffix, counter);

      if self.pending_deletes.lock().contains(&name) {
        continue;
      }

      let file_path = self.directory.join(&name);
      match File::options()
        .write(true)
        .create_new(true)
        .open(&file_path)
      {
        Ok(file) => {
          return OutputStreamIndexOutput::new(
            format!("FSIndexOutput(path=\"{}\")", file_path.display()),
            name,
            file,
            CHUNK_SIZE,
          );
        },
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
          // Retry with the next counter value.
          continue;
        },
        Err(e) => {
          return Err(LuceneError::io_with_path(
            file_path.to_string_lossy().into_owned(),
            e,
          ));
        },
      }
    }
  }

  fn sync(&self, names: &[String]) -> Result<()> {
    self.ensure_open()?;
    let mut file_path = PathBuf::new();
    for name in names {
      file_path.clear();
      file_path.push(&self.directory);
      file_path.push(name);
      IOUtils::fsync(&file_path, false)?;
    }
    Self::maybe_delete_pending_files(
      &self.directory,
      &mut self.pending_deletes.lock(),
      &self.ops_since_last_delete,
    )?;
    Ok(())
  }

  fn sync_metadata(&self) -> Result<()> {
    self.ensure_open()?;
    // TODO: Consider syncing directory metadata after removing old segments_N files to help
    // list_commits.
    IOUtils::fsync(&self.directory, true)?;
    Self::maybe_delete_pending_files(
      &self.directory,
      &mut self.pending_deletes.lock(),
      &self.ops_since_last_delete,
    )?;
    Ok(())
  }

  fn rename(&self, source: &str, dest: &str) -> Result<()> {
    self.ensure_open()?;
    let mut pending_deletes = self.pending_deletes.lock();
    if pending_deletes.contains(source) {
      return Err(LuceneError::not_such_file(format!(
        "File \"{source}\" is pending delete and cannot be moved"
      )));
    }
    Self::maybe_delete_pending_files(
      &self.directory,
      &mut pending_deletes,
      &self.ops_since_last_delete,
    )?;

    if pending_deletes.remove(dest) {
      // Retry deletion, then clear the name again in case the retry put it back.
      Self::private_delete_file(&self.directory, dest, true, &mut pending_deletes)?;
      pending_deletes.remove(dest);
    }
    drop(pending_deletes);

    let source_path = self.directory.join(source);
    let dest_path = self.directory.join(dest);

    fs::rename(source_path, dest_path).map_err(LuceneError::io)?;

    Ok(())
  }

  type IndexInput = T::Output;
  fn open_input(&self, name: &str, context: &IOContext) -> Result<Self::IndexInput> {
    self.ensure_open()?;
    self.ensure_can_read(name)?;
    self
      .sub_fs_directory
      .open_input(name, context, &self.directory)
  }

  type Lock = D::Lock;

  fn obtain_lock(&self, name: &str) -> Result<Self::Lock> {
    self.base.obtain_lock(&self.directory, name)
  }

  fn get_pending_deletions(&self) -> Result<HashSet<String>> {
    let mut pending_deletes = self.pending_deletes.lock();
    Self::delete_pending_files(&self.directory, &mut pending_deletes)?;
    if pending_deletes.is_empty() {
      Ok(HashSet::new())
    } else {
      Ok(pending_deletes.clone())
    }
  }

  #[cfg(test)]
  fn is_fs_directory(&self) -> bool {
    true
  }

  fn ensure_open(&self) -> Result<()> {
    self.base.ensure_open()
  }
}

impl<D, T> CloseableRef for FSDirectory<D, T>
where
  D: LockFactory,
  T: FSDirectoryBase,
{
  fn close(&self) -> Result<()> {
    self.base.close();
    let mut pending_deletes = self.pending_deletes.lock();
    Self::delete_pending_files(&self.directory, &mut pending_deletes)?;
    Ok(())
  }
}
impl<D, T> Drop for FSDirectory<D, T>
where
  D: LockFactory,
  T: FSDirectoryBase,
{
  fn drop(&mut self) {
    let _ = self.close();
  }
}

impl<D, T> Display for FSDirectory<D, T>
where
  D: LockFactory,
  T: FSDirectoryBase,
{
  fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
    write!(
      f,
      "{}@{} lockFactory={}",
      self.sub_fs_directory,
      self.directory.display(),
      self.base.lock_factory,
    )
  }
}

impl<D, T> BaseDirectory for FSDirectory<D, T>
where
  D: LockFactory,
  T: FSDirectoryBase,
{
  type LockFactory = D;

  fn get_lock_factory(&self) -> &BaseDirectoryBase<Self::LockFactory> {
    &self.base
  }
}

/// Buffer size for filesystem outputs, in bytes.
const CHUNK_SIZE: usize = 8192;
