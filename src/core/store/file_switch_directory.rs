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
use crate::core::store::IOContext;
use crate::core::store::directory::Directory;
use crate::core::util::HasIdentity;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use parking_lot::ReentrantMutex;
use std::collections::HashSet;
use std::fmt::{Display, Formatter};
use std::io::{Error, ErrorKind};
use std::sync::atomic::{AtomicBool, Ordering};
fn embedded_extension(name: &str) -> Option<&str> {
  name.split('.').skip(1).find_map(|part| {
    let len = part.bytes().take_while(u8::is_ascii_alphabetic).count();
    (len != 0).then(|| &part[..len])
  })
}

/// Returns the suffix after the last dot, or `""` if there is no dot. For
/// `.tmp` files, prefer the first run of ASCII letters immediately after an
/// earlier dot. Fall back to `"tmp"` if no embedded extension is found.
pub fn get_extension(name: &str) -> &str {
  let Some(index) = name.rfind('.') else {
    return "";
  };

  let ext = &name[index + 1..];
  if ext == "tmp" {
    embedded_extension(&name[..index]).unwrap_or(ext)
  } else {
    ext
  }
}

/// Routes files and lock requests between two directories by extension.
///
/// Names with one of the configured extensions go to the primary directory.
/// All others go to the secondary directory. The set stays fixed and supports
/// concurrent lookups. Both directories should use the same locking mechanism.
///
/// This API is experimental.
pub struct FileSwitchDirectory<D>
where
  D: Directory,
{
  secondary_dir: D,
  primary_dir: D,
  primary_extensions: HashSet<String>,
  do_close: AtomicBool,
  close_lock: ReentrantMutex<()>,
  id: Identity,
}

impl<D> FileSwitchDirectory<D>
where
  D: Directory,
{
  pub fn new<I, S>(
    primary_extensions: I,
    primary_dir: D,
    secondary_dir: D,
    do_close: bool,
  ) -> Result<Self>
  where
    I: IntoIterator<Item = S>,
    S: Into<String>,
  {
    let primary_extensions = primary_extensions
      .into_iter()
      .map(Into::into)
      .collect::<HashSet<String>>();
    if primary_extensions.contains("tmp") {
      return Err(LuceneError::illegal_argument("tmp is a reserved extension"));
    }
    Ok(Self {
      secondary_dir,
      primary_dir,
      primary_extensions,
      do_close: AtomicBool::new(do_close),
      close_lock: ReentrantMutex::new(()),
      id: Identity::new(),
    })
  }

  /// Return the primary directory.
  pub fn get_primary_dir(&self) -> &D {
    &self.primary_dir
  }

  /// Return the secondary directory.
  pub fn get_secondary_dir(&self) -> &D {
    &self.secondary_dir
  }

  #[cfg(test)]
  pub(crate) fn get_secondary_dir_mut(&mut self) -> &mut D {
    &mut self.secondary_dir
  }

  fn get_directory(&self, name: &str) -> &D {
    if self.is_primary(name) {
      &self.primary_dir
    } else {
      &self.secondary_dir
    }
  }

  fn is_primary(&self, name: &str) -> bool {
    self.primary_extensions.contains(get_extension(name))
  }

  fn is_no_such_file(error: &LuceneError) -> bool {
    match error.kind() {
      LuceneErrorKind::NoSuchFile(_) => true,
      LuceneErrorKind::Io { source, .. } | LuceneErrorKind::IoWithPath { source, .. } => {
        source.kind() == ErrorKind::NotFound
      },
      _ => false,
    }
  }
}

impl<D> Display for FileSwitchDirectory<D>
where
  D: Directory,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{}(primary={}, secondary={})",
      std::any::type_name::<Self>(),
      self.primary_dir,
      self.secondary_dir
    )
  }
}

impl<D> CloseableRef for FileSwitchDirectory<D>
where
  D: Directory,
{
  fn close(&self) -> Result<()> {
    // Skip coordination when the directories are caller-owned or a previous
    // close succeeded. Publish success only after closing both delegates.
    if !self.do_close.load(Ordering::Acquire) {
      return Ok(());
    }
    let _guard = self.close_lock.lock();
    if self.do_close.load(Ordering::Relaxed) {
      IOUtils::close((Some(&self.primary_dir), Some(&self.secondary_dir)))?;
      self.do_close.store(false, Ordering::Release);
    }
    Ok(())
  }
}
impl<D> Drop for FileSwitchDirectory<D>
where
  D: Directory,
{
  fn drop(&mut self) {
    let _ = self.close();
  }
}

impl<D> HasIdentity for FileSwitchDirectory<D>
where
  D: Directory,
{
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl<D> Directory for FileSwitchDirectory<D>
where
  D: Directory,
{
  fn list_all(&self) -> Result<Vec<String>> {
    let mut files = Vec::new();
    // One filesystem directory may not yet exist if all writes have gone to
    // the other one. A missing directory alone need not fail the listing
    // (LUCENE-3380).
    let mut exc = None;
    match self.primary_dir.list_all() {
      Ok(mut primary_files) => {
        // Filter in place even if both directories refer to the same path.
        // A name pending deletion on one side must stay hidden on the other.
        // This allows files such as term dictionaries to use memory mapping
        // while others use positional reads. If the secondary list is empty,
        // we can return the primary allocation directly.
        primary_files.retain(|file| self.primary_extensions.contains(get_extension(file)));
        files = primary_files;
      },
      Err(err) if Self::is_no_such_file(&err) => {
        exc = Some(err);
      },
      Err(err) => return Err(err),
    }
    let secondary_files = match self.secondary_dir.list_all() {
      Ok(mut secondary_files) => {
        secondary_files.retain(|file| !self.primary_extensions.contains(get_extension(file)));
        secondary_files
      },
      Err(err) if Self::is_no_such_file(&err) => {
        // Both directories returned a not-found I/O error.
        // Return the first error.
        if let Some(exc) = exc {
          return Err(exc);
        }
        // The secondary directory returned a not-found I/O error,
        // and the primary is empty.
        if files.is_empty() {
          return Err(err);
        }
        return Ok(files);
      },
      Err(err) => return Err(err),
    };
    // The primary directory returned a not-found I/O error,
    // and the secondary is empty.
    if let Some(exc) = exc
      && secondary_files.is_empty()
    {
      return Err(exc);
    }
    if files.is_empty() {
      return Ok(secondary_files);
    }
    if secondary_files.is_empty() {
      return Ok(files);
    }

    // Each filtered list is still sorted. Merge the two lists in one pass.
    let mut combined = Vec::with_capacity(files.len() + secondary_files.len());
    let mut primary = files.into_iter().peekable();
    let mut secondary = secondary_files.into_iter().peekable();
    while let (Some(p), Some(s)) = (primary.peek(), secondary.peek()) {
      combined.extend(if p <= s {
        primary.next()
      } else {
        secondary.next()
      });
    }
    combined.extend(primary);
    combined.extend(secondary);
    Ok(combined)
  }

  fn delete_file(&self, name: &str) -> Result<()> {
    self.get_directory(name).delete_file(name)
  }

  fn file_length(&self, name: &str) -> Result<usize> {
    self.get_directory(name).file_length(name)
  }

  fn create_output(&self, name: &str, context: &IOContext) -> Result<Self::IndexOutput> {
    self.get_directory(name).create_output(name, context)
  }

  type IndexOutput = D::IndexOutput;

  fn create_temp_output(
    &self,
    prefix: &str,
    suffix: &str,
    context: &IOContext,
  ) -> Result<Self::IndexOutput> {
    // A rename cannot cross directories. Prefer an embedded extension in
    // the prefix, then the suffix, matching the lookup order for the generated
    // name. The reserved fallback tmp routes to the secondary directory.
    let extension = embedded_extension(prefix)
      .or_else(|| embedded_extension(suffix))
      .unwrap_or("tmp");
    let directory = if self.primary_extensions.contains(extension) {
      &self.primary_dir
    } else {
      &self.secondary_dir
    };
    directory.create_temp_output(prefix, suffix, context)
  }

  fn sync(&self, names: &[String]) -> Result<()> {
    // If the two routes form contiguous runs, borrow slices of the original
    // names. Interleaved routes require separate lists. Sync the primary first.
    if let Some(first) = names.first() {
      let primary = self.is_primary(first);
      let split = names
        .iter()
        .position(|name| self.is_primary(name) != primary)
        .unwrap_or(names.len());
      let (first_group, second_group) = names.split_at(split);
      if second_group
        .iter()
        .all(|name| self.is_primary(name) != primary)
      {
        let (primary_names, secondary_names) = if primary {
          (first_group, second_group)
        } else {
          (second_group, first_group)
        };
        self.primary_dir.sync(primary_names)?;
        return self.secondary_dir.sync(secondary_names);
      }
    }

    let mut primary_names = smallvec::SmallVec::<String, 2>::new();
    let mut secondary_names = smallvec::SmallVec::<String, 2>::new();

    for name in names {
      if self.primary_extensions.contains(get_extension(name)) {
        primary_names.push(name.clone());
      } else {
        secondary_names.push(name.clone());
      }
    }

    self.primary_dir.sync(&primary_names)?;
    self.secondary_dir.sync(&secondary_names)
  }

  fn sync_metadata(&self) -> Result<()> {
    self.primary_dir.sync_metadata()?;
    self.secondary_dir.sync_metadata()
  }

  fn rename(&self, source: &str, dest: &str) -> Result<()> {
    // A rename must stay on the same side. The usual commit rename works
    // because pending_segments_N and segments_N both lack an extension.
    let source_is_primary = self.is_primary(source);
    if source_is_primary != self.is_primary(dest) {
      return Err(LuceneError::io(Error::other(format!(
        "{source} -> {dest}: source and dest are in different directories"
      ))));
    }
    let directory = if source_is_primary {
      &self.primary_dir
    } else {
      &self.secondary_dir
    };
    directory.rename(source, dest)
  }

  type IndexInput = D::IndexInput;

  fn open_input(&self, name: &str, context: &IOContext) -> Result<Self::IndexInput> {
    self.get_directory(name).open_input(name, context)
  }

  type Lock = D::Lock;

  fn obtain_lock(&self, name: &str) -> Result<Self::Lock> {
    self.get_directory(name).obtain_lock(name)
  }

  fn get_pending_deletions(&self) -> Result<HashSet<String>> {
    let mut primary_deletions = self.primary_dir.get_pending_deletions()?;
    let secondary_deletions = self.secondary_dir.get_pending_deletions()?;
    if primary_deletions.is_empty() && secondary_deletions.is_empty() {
      Ok(HashSet::new())
    } else {
      primary_deletions.extend(secondary_deletions);
      Ok(primary_deletions)
    }
  }
}
