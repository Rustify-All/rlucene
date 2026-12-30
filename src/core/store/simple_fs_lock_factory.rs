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
use std::fmt::{Display, Formatter};
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use crate::core::store::fs_lock_factory::FSLockFactory;
use crate::core::store::lock::Lock;
use crate::core::store::lock_factory::LockFactory;
use crate::core::util::close::{CloseableRef, CloseableWrite};
use crate::core::util::error::lucene_error::{CaughtResultExt, LuceneError, Result};
use parking_lot::Mutex;

/// Implements [`LockFactory`] using [`OpenOptions::create_new`](std::fs::OpenOptions::create_new).
///
/// An abnormal exit can leave the write lock file in place. If a new writer
/// reports `LockObtainFailed`, you may need to remove the stale file manually.
/// Verify that no writer is active first, since deleting an active lock can
/// corrupt the index.
///
/// Before changing the lock implementation, stop all writers, switch every
/// process using the index and clear leftover lock files before restarting.
/// Different locking implementations cannot coordinate with one another.
///
/// To check lock ownership in a particular environment, use
/// [`VerifyingLockFactory`](crate::core::store::verifying_lock_factory::VerifyingLockFactory).
pub struct SimpleFSLockFactory;

impl Default for SimpleFSLockFactory {
  fn default() -> Self {
    Self::new()
  }
}

impl SimpleFSLockFactory {
  pub fn new() -> Self {
    Self
  }
}

impl LockFactory for SimpleFSLockFactory {
  type Lock = SimpleFSLock;

  fn obtain_lock(&self, dir: &Path, lock_name: &str) -> Result<Self::Lock> {
    FSLockFactory::obtain_lock(self, dir, lock_name)
  }
}

impl Display for SimpleFSLockFactory {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "SimpleFSLockFactory")
  }
}

impl FSLockFactory for SimpleFSLockFactory {
  fn obtain_fs_lock(&self, dir: &Path, lock_name: &str) -> Result<Self::Lock> {
    // Create the lock directory if needed.
    fs::create_dir_all(dir)
      .map_err(|e| LuceneError::io_with_path(dir.to_string_lossy().into_owned(), e))?;

    let lock_file = dir.join(lock_name);
    // Exclusive creation fails when the lock file already exists.
    match OpenOptions::new()
      .write(true)
      .create_new(true)
      .open(&lock_file)
    {
      Ok(file) => {
        file.close()?;
        // Record the creation time if available, falling back to modification
        // time. Validation uses the same choice to detect replacement.
        let metadata = fs::metadata(&lock_file)
          .map_err(|e| LuceneError::io_with_path(lock_file.to_string_lossy().into_owned(), e))?;
        let creation_time = metadata
          .created()
          .or_else(|_| metadata.modified())
          .map_err(|e| LuceneError::io_with_path(lock_file.to_string_lossy().into_owned(), e))?;
        Ok(SimpleFSLock::new(lock_file, creation_time))
      },
      Err(e) if e.kind() == ErrorKind::AlreadyExists || e.kind() == ErrorKind::PermissionDenied => {
        // Treat both AlreadyExists and PermissionDenied as acquisition failures.
        // Attach the filesystem error so callers can distinguish the two.
        let error = LuceneError::io_with_path(lock_file.to_string_lossy().into_owned(), e);
        let mut lock_obtain_failed_error =
          LuceneError::lock_obtain_failed(format!("Lock held elsewhere: {}", lock_file.display()));
        lock_obtain_failed_error.add_suppressed(error);
        Err(lock_obtain_failed_error)
      },
      Err(e) => Err(LuceneError::io_with_path(
        lock_file.to_string_lossy().into_owned(),
        e,
      )),
    }
  }
}

pub struct SimpleFSLock {
  pub(crate) path: PathBuf,
  pub(crate) creation_time: SystemTime,
  pub(crate) closed: AtomicBool,
  close_lock: Mutex<()>,
}

impl SimpleFSLock {
  pub(crate) fn new(path: PathBuf, creation_time: SystemTime) -> Self {
    Self {
      path,
      creation_time,
      closed: AtomicBool::new(false),
      close_lock: Mutex::new(()),
    }
  }
}

impl Display for SimpleFSLock {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "SimpleFSLock(path={},creationTime={:?})",
      self.path.display(),
      self.creation_time
    )
  }
}

impl CloseableRef for SimpleFSLock {
  fn close(&self) -> Result<()> {
    if self.closed.load(Ordering::Acquire) {
      return Ok(());
    }
    let _guard = self.close_lock.lock();
    if self.closed.load(Ordering::SeqCst) {
      return Ok(());
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
      // Removing a replaced lock file could invalidate another writer's lock.
      // Check ownership as closely as possible before attempting removal.
      if let Some(cause) =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.ensure_valid()))
          .caught_failure("panic while validating a lock before release")
      {
        // The caller may need to inspect the lock file manually.
        let mut error = LuceneError::lock_release_failed(
          "Lock file cannot be safely removed. Manual intervention is recommended.",
        );
        error.add_suppressed(cause);
        return Err(error);
      }

      // Removal can still fail after validation, leaving the directory locked.
      if let Some(cause) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fs::remove_file(&self.path).map_err(LuceneError::from)
      }))
      .caught_failure("panic while removing a lock file")
      {
        let mut error = LuceneError::lock_release_failed(
          "Unable to remove lock file. Manual intervention is recommended",
        );
        error.add_suppressed(cause);
        return Err(error);
      }
      Ok(())
    }));

    self.closed.store(true, Ordering::SeqCst);
    unwrap_caught_result!(result)
  }
}

impl Lock for SimpleFSLock {
  fn ensure_valid(&self) -> Result<()> {
    if self.closed.load(Ordering::SeqCst) {
      return Err(LuceneError::already_closed(format!(
        "Lock instance already released: {self}"
      )));
    }

    // A missing path or a changed timestamp suggests the file was replaced.
    let metadata = fs::metadata(&self.path)
      .map_err(|e| LuceneError::io_with_path(self.path.to_string_lossy().into_owned(), e))?;
    let creation_time = metadata
      .created()
      .or_else(|_| metadata.modified())
      .map_err(|e| LuceneError::io_with_path(self.path.to_string_lossy().into_owned(), e))?;
    #[cfg(target_os = "macos")]
    let changed = {
      // Compare the chosen timestamps at whole-second precision on macOS.
      // Floor both SystemTime values, including those before the epoch.
      let [expected, actual] = [self.creation_time, creation_time].map(|time| {
        match time.duration_since(SystemTime::UNIX_EPOCH) {
          Ok(duration) => i128::from(duration.as_secs()),
          Err(error) => {
            let duration = error.duration();
            -i128::from(duration.as_secs()) - i128::from(duration.subsec_nanos() != 0)
          },
        }
      });
      expected != actual
    };
    #[cfg(not(target_os = "macos"))]
    let changed = self.creation_time != creation_time;
    if changed {
      return Err(LuceneError::already_closed(format!(
        "Underlying file changed by an external force at {creation_time:?}, (lock={self})"
      )));
    }

    Ok(())
  }
}

impl Drop for SimpleFSLock {
  fn drop(&mut self) {
    self
      .close()
      .unwrap_or_else(|e| eprintln!("Failed to release lock on drop: {}", e));
  }
}
