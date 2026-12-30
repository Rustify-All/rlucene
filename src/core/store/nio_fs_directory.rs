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
use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::RwLock;

use crate::core::store::buffered_index_input::buffer_size;
use crate::core::store::fs_directory::FSDirectory;
use crate::core::store::fs_directory_base::FSDirectoryBase;
use crate::core::store::lock_factory::LockFactory;
use crate::core::store::native_fs_lock_factory::NativeFSLockFactory;
use crate::core::store::{BufferedIndexInput, BufferedIndexInputBase, IOContext, fs_lock_factory};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{ReadableCursorExt, TryIntoInt};

/// An [`FSDirectory`] backend using positional reads on `std::fs::File`.
/// Multiple threads can read the same file using independent positions.
/// Writes go through [`OutputStreamIndexOutput`](crate::core::store::output_stream_index_output::OutputStreamIndexOutput).
pub struct NIOFSDirectory;

impl Default for NIOFSDirectory {
  fn default() -> Self {
    Self
  }
}

impl NIOFSDirectory {
  /// Creates a new NIOFS-backed [`FSDirectory`] for the named location using
  /// the default lock factory.
  ///
  /// The directory is created at the named location if it does not yet exist.
  /// Propagates filesystem errors while creating it.
  pub fn new<P>(directory: P) -> Result<FSDirectory<NativeFSLockFactory, Self>>
  where
    P: Into<PathBuf>,
  {
    Self::with_lock_factory(directory, fs_lock_factory::get_default())
  }

  /// Creates a new NIOFS-backed [`FSDirectory`] for the named location using
  /// the provided lock factory.
  ///
  /// The directory is created at the named location if it does not yet exist.
  /// Propagates filesystem errors while creating it.
  pub fn with_lock_factory<D, P>(directory: P, lock_factory: D) -> Result<FSDirectory<D, Self>>
  where
    D: LockFactory,
    P: Into<PathBuf>,
  {
    FSDirectory::with_lock_factory(directory, lock_factory, Self)
  }
}

impl Display for NIOFSDirectory {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "NIOFSDirectory")
  }
}

impl FSDirectoryBase for NIOFSDirectory {
  type Output = BufferedIndexInput<NIOFSIndexInput>;
  /// Opens `name` under the supplied directory path. When called through
  /// [`FSDirectory`], pending deletions have already been excluded.
  fn open_input(&self, name: &str, context: &IOContext, path: &Path) -> Result<Self::Output> {
    let file_path = path.join(name);
    let file = match File::open(&file_path) {
      Ok(file) => file,
      Err(err) => {
        let file_name = file_path.to_string_lossy().into_owned();
        return Err(LuceneError::io_with_path(file_name, err));
      },
    };
    let resource_desc: Arc<str> =
      format!("NIOFSIndexInput(path=\"{}\")", file_path.display()).into();
    let buffer_size = buffer_size(context);
    let index_input =
      NIOFSIndexInput::with_description(file, Arc::clone(&resource_desc), buffer_size)?;
    BufferedIndexInput::with_description(index_input, resource_desc, buffer_size)
  }
}

/// Read at most 16,384 bytes in one positional I/O operation.
const CHUNK_SIZE: usize = 16384;

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], pos: u64) -> std::io::Result<usize> {
  use std::os::unix::fs::FileExt;
  file.read_at(buf, pos)
}

#[cfg(windows)]
fn read_at(file: &File, buf: &mut [u8], pos: u64) -> std::io::Result<usize> {
  use std::os::windows::fs::FileExt;
  file.seek_read(buf, pos)
}

/// Reads at explicit offsets in a file shared by clones and slices. Closing
/// the original removes the shared handle. Subsequent backend reads through
/// any view report that the file is closed.
pub struct NIOFSIndexInput {
  /// The shared file we will read from.
  shared: Arc<NIOFSIndexInputShared>,
  /// Clones and slices share the handle but their close method leaves it open.
  is_clone: bool,
  /// First visible byte in the file. A slice may begin at a nonzero offset.
  off: usize,
  /// Exclusive end offset, equal to the start plus the visible length.
  end: usize,
  resource_desc: Arc<str>,
  buffer_size: usize,
}

struct NIOFSIndexInputShared {
  file: RwLock<Option<File>>,
}

impl NIOFSIndexInput {
  pub fn new(file: File, resource_desc: &str, buffer_size: usize) -> Result<Self> {
    Self::with_description(file, resource_desc, buffer_size)
  }

  fn with_description(
    file: File,
    resource_desc: impl Into<Arc<str>>,
    buffer_size: usize,
  ) -> Result<Self> {
    let metadata = file.metadata()?;
    let len = metadata.len().try_convert()?;
    Ok(Self {
      shared: Arc::new(NIOFSIndexInputShared {
        file: RwLock::new(Some(file)),
      }),
      is_clone: false,
      off: 0,
      end: len,
      resource_desc: resource_desc.into(),
      buffer_size,
    })
  }
  fn with_range(
    shared: Arc<NIOFSIndexInputShared>,
    off: usize,
    length: usize,
    resource_desc: Arc<str>,
    buffer_size: usize,
  ) -> Self {
    Self {
      shared,
      is_clone: true,
      off,
      end: off + length,
      resource_desc,
      buffer_size,
    }
  }
  pub fn get_buffer_size(&self) -> usize {
    self.buffer_size
  }
}

impl crate::core::util::clone::TryClone for NIOFSIndexInput {
  fn try_clone(&self) -> Result<Self>
  where
    Self: Sized,
  {
    Ok(Self {
      shared: Arc::clone(&self.shared),
      is_clone: true,
      off: self.off,
      end: self.end,
      resource_desc: self.resource_desc.clone(),
      buffer_size: self.buffer_size,
    })
  }
}

impl CloseableRef for NIOFSIndexInput {
  fn close(&self) -> Result<()> {
    if !self.is_clone {
      self.shared.file.write().take();
    }
    Ok(())
  }
}

impl BufferedIndexInputBase for NIOFSIndexInput {
  fn seek_internal(&self, pos: usize) -> Result<()> {
    if pos > self.length() {
      return Err(LuceneError::eof(format!(
        "read past EOF: pos={} vs length={} in {}",
        pos,
        self.length(),
        self,
      )));
    }
    Ok(())
  }

  /// Reads `len` bytes from `file_pointer` relative to this input into `buffer`
  /// at its current position. Each positional read transfers up to `CHUNK_SIZE`
  /// bytes, advancing the destination cursor by the amount actually read.
  /// The caller must provide room for the entire request.
  ///
  /// # Errors
  ///
  /// Returns `AlreadyClosed` if the file has been closed, or an EOF error if
  /// the range exceeds this input or the file ends mid-read. Propagates other
  /// I/O errors without rolling back previous chunks.
  fn read_internal(
    &self,
    buffer: &mut Cursor<Vec<u8>>,
    len: usize,
    file_pointer: usize,
  ) -> Result<()> {
    debug_assert!(buffer.remain()? >= len, "buffer overflow");
    let file = self.shared.file.read();
    let file = file
      .as_ref()
      .ok_or_else(|| LuceneError::already_closed(format!("Already closed: {self}")))?;

    let input_length = self.length();
    if file_pointer > input_length || len > input_length - file_pointer {
      return Err(LuceneError::eof(format!(
        "read past EOF: position={file_pointer} len={len} input length={input_length}"
      )));
    }

    let mut pos = self.off + file_pointer;
    let mut read_length = len;
    while read_length > 0 {
      // Cap each positional read at CHUNK_SIZE, including retries after short reads.
      let to_read = CHUNK_SIZE.min(read_length);

      // Write into the destination at its current cursor position.
      let buffer_start = buffer.position() as usize;
      let buffer_end = buffer_start + to_read;
      let buffer_slice = &mut buffer.get_mut()[buffer_start..buffer_end];

      let bytes_read = read_at(file, buffer_slice, pos as u64).map_err(LuceneError::io)?;

      // Even after checking the requested range, the file could have changed.
      if bytes_read == 0 {
        return Err(LuceneError::eof(format!(
          "read past EOF during chunk read: position={} chunk size={} end={}",
          pos, to_read, self.end
        )));
      }

      // Advance by the actual number of bytes returned, which may be smaller
      // than the requested chunk.
      pos += bytes_read;
      read_length -= bytes_read;
      // Preserve destination progress even if a later read fails.
      buffer.set_position(buffer.position() + bytes_read as u64);
    }

    // A successful return requires the entire requested range.
    debug_assert_eq!(
      read_length, 0,
      "Unexpected remaining length after read: {read_length}"
    );
    Ok(())
  }

  type Slice = BufferedIndexInput<NIOFSIndexInput>;

  fn slice(&self, slice_description: &str, offset: usize, length: usize) -> Result<Self::Slice> {
    let input_length = self.length();
    if offset > input_length || length > input_length - offset {
      return Err(LuceneError::illegal_argument(format!(
        "slice() {} out of bounds: offset={}, length={}, fileLength={}: {}",
        slice_description, offset, length, input_length, self
      )));
    }

    let resource_desc: Arc<str> = format!("{} [slice={slice_description}]", self).into();
    let sub_index_input = NIOFSIndexInput::with_range(
      Arc::clone(&self.shared),
      self.off + offset,
      length,
      Arc::clone(&resource_desc),
      self.buffer_size,
    );
    BufferedIndexInput::with_description(sub_index_input, resource_desc, self.buffer_size)
  }
  fn length(&self) -> usize {
    self.end - self.off
  }
}

impl Display for NIOFSIndexInput {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", self.resource_desc)
  }
}
