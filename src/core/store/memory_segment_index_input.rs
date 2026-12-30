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

use crate::core::store::data_input_ext::DataInputExt;
use crate::core::store::random_access_input::RandomAccessInput;
use crate::core::store::{DataInput, IndexInput, ReadAdvice};
#[cfg(unix)]
use crate::core::store::{native_access::NativeAccess, posix_native_access::PosixNativeAccess};
#[cfg(unix)]
use crate::core::util::bit_util::BitUtil;
use crate::core::util::clone::TryClone;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::Eof;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::group_vint_util::{GroupVIntUtil, IntReader};
use crate::core::util::{CoreHelper, TryIntoInt};
#[cfg(unix)]
use memmap2::Advice;
use memmap2::{Mmap, MmapOptions};
use parking_lot::Mutex;
use std::borrow::Cow;
use std::fmt::{Display, Formatter};
use std::fs::File;
use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

/// Immutable mappings are owned once for the whole file. A borrowed random read
/// stays valid while an input retains its owner. The last owner releases the mappings.
struct MappedFile {
  resource_desc: Box<str>,
  segments: Box<[Mmap]>,
  #[cfg(unix)]
  consecutive_prefetch_hit_count: AtomicI32,
}

/// Immutable native-float view for scorers and merge readers. On little-endian
/// targets the input must contain exactly the requested nonempty array in one
/// mapping with suitable alignment. The view retains the mapped file, so a
/// reader can use it independently of the input cursor.
pub struct MappedFloatVectors {
  file: Arc<MappedFile>,
  segment: usize,
  start: usize,
  length: usize,
  dimension: usize,
}

impl MappedFloatVectors {
  pub(crate) fn dimension(&self) -> usize {
    self.dimension
  }

  #[inline]
  pub(crate) fn as_slice(&self) -> Option<&[f32]> {
    let map = self.file.segments.get(self.segment)?;
    let bytes = map.get(self.start..self.start.checked_add(self.length)?)?;
    wide::bytemuck::try_cast_slice::<u8, f32>(bytes).ok()
  }
}

struct SegmentState {
  index: usize,
  // Private stable view retained by the input's immutable MappedFile.
  current: &'static [u8],
}

impl SegmentState {
  fn current_byte(&self, pos: usize) -> Option<u8> {
    self.current.get(pos).copied()
  }

  fn current_range(&self, pos: usize, len: usize) -> Option<&[u8]> {
    if len > self.current.len().checked_sub(pos)? {
      return None;
    }
    self.current.get(pos..pos + len)
  }

  fn current_slice(&self) -> &[u8] {
    self.current
  }

  fn new(file: &MappedFile, range: (usize, usize, u32)) -> Self {
    let (start, length, power) = range;
    let mask = (1usize << power) - 1;
    let first = start >> power;
    let offset = start & mask;
    let single = (offset + length) >> power == 0;
    let current_slice = file.segments.get(first).map_or(&[][..], |mapping| {
      if single {
        &mapping[offset..offset + length]
      } else {
        &mapping[..]
      }
    });
    // SAFETY: callers retain file in the enclosing input. Mmap allocations are
    // immutable and stable; the private view is not exposed with its extended
    // lifetime. Public/current_slice borrows stay tied to the retaining input.
    let current = unsafe { &*(current_slice as *const [u8]) };
    SegmentState { index: 0, current }
  }
}

/// An input retaining the file’s immutable mappings through shared ownership.
/// A power-of-two chunk size allows addressing by shift and mask. Single-segment
/// views cache just their visible bytes. Multi-segment views account for the
/// initial offset in their cursor. A view ending exactly on a chunk boundary
/// can have a final logical segment of length zero.
///
/// `close()` is a compatibility no-op. Clones and slices have independent
/// cursors and remain readable when another view is dropped. The last owner,
/// including a retained float view, releases the mappings.
// Keep frequently accessed cursor fields together instead of allowing the
// default field reordering to spread them across the struct.
#[repr(C)]
pub struct MemorySegmentIndexInput {
  // Keep the written position apart from the immutable current range so that
  // a paired load does not span the position store on sequential reads.
  // The position is relative to the current segment.
  position: AtomicUsize,
  state: Mutex<SegmentState>,
  single_segment: bool,
  consecutive_prefetch_hit_count: AtomicI32,
  // Immutable mapping and visible-range information need no cursor lock.
  file: Arc<MappedFile>,
  start: usize,
  length: usize,
  power: u32,
  resource_desc_suffix: ResourceDescriptionSuffix,
  #[cfg(unix)]
  native_access: PosixNativeAccess,
  // Sequential get_bytes can return a borrowed scratch slice when it has
  // to copy bytes from multiple mappings.
  scratch: Vec<u8>,
}

/// An absolute-read slice with a private input. Crossing a mapping boundary
/// can update its fallback cursor without affecting the parent input.
pub struct MemorySegmentRandomAccessInput {
  input: MemorySegmentIndexInput,
}

#[derive(Clone)]
enum ResourceDescriptionSuffix {
  Inline { bytes: [u8; 22], len: u8 },
  Heap(Box<str>),
}

impl ResourceDescriptionSuffix {
  fn new() -> Self {
    Self::Inline {
      bytes: [0; 22],
      len: 0,
    }
  }

  fn as_bytes(&self) -> &[u8] {
    match self {
      Self::Inline { bytes, len } => &bytes[..*len as usize],
      Self::Heap(value) => value.as_bytes(),
    }
  }

  fn extend(&self, slice_description: &str) -> Result<Self> {
    let suffix = self.as_bytes();
    let new_len = suffix.len() + " [slice=]".len() + slice_description.len();
    if new_len <= 22 {
      let mut bytes = [0; 22];
      let mut offset = suffix.len();
      bytes[..offset].copy_from_slice(suffix);
      bytes[offset..offset + " [slice=".len()].copy_from_slice(b" [slice=");
      offset += " [slice=".len();
      bytes[offset..offset + slice_description.len()].copy_from_slice(slice_description.as_bytes());
      bytes[new_len - 1] = b']';
      Ok(Self::Inline {
        bytes,
        len: new_len as u8,
      })
    } else {
      let suffix = std::str::from_utf8(suffix)
        .map_err(|_| LuceneError::illegal_state("invalid resource description suffix"))?;
      let mut value = String::with_capacity(new_len);
      value.push_str(suffix);
      value.push_str(" [slice=");
      value.push_str(slice_description);
      value.push(']');
      Ok(Self::Heap(value.into_boxed_str()))
    }
  }
}

impl MemorySegmentIndexInput {
  #[cold]
  fn read_single_scalar_eof(&mut self) -> Eof {
    let state = self.state.get_mut();
    let position = self.position.get_mut();
    // Consume the remaining bytes before incrementing the segment index,
    // matching byte-wise reads of a partial scalar in a single segment.
    if *position < state.current.len() {
      *position = state.current.len();
    }
    Self::advance_segment(state);
    Self::scalar_eof()
  }
  #[cold]
  fn scalar_eof() -> Eof {
    Eof::new("read past EOF")
  }
  fn advance_segment(state: &mut SegmentState) {
    // The index advances even on a later EOF. Only a successful load can
    // replace the cached bytes and reset the position in the new segment.
    state.index += 1;
  }

  fn load_segment(
    file: &MappedFile,
    range: (usize, usize, u32),
    state: &mut SegmentState,
    index: usize,
  ) -> Result<()> {
    let (start, length, power) = range;
    let mask = (1usize << power) - 1;
    let first = start >> power;
    let offset = start & mask;
    let last = (offset + length) >> power;
    if index > last {
      return Err(Self::eof());
    }
    // Resolve first: a failed directory advance must retain the old mapping.
    let current_slice = file.segments.get(first + index).map_or(&[][..], |mapping| {
      if last == 0 {
        &mapping[offset..offset + length]
      } else if index == last {
        &mapping[..(offset + length) & mask]
      } else {
        &mapping[..]
      }
    });
    // SAFETY: the input or local file borrow retains every mapping used by this
    // private cursor. Replacing the view never changes the backing allocation;
    // any returned public slice has the lifetime of the retaining input borrow.
    state.current = unsafe { &*(current_slice as *const [u8]) };
    Ok(())
  }

  #[cfg(unix)]
  fn count(&self) -> usize {
    (((self.start & ((1usize << self.power) - 1)) + self.length) >> self.power) + 1
  }
  #[cold]
  fn eof() -> LuceneError {
    LuceneError::eof("read past EOF")
  }

  /// Returns the mapping, starting offset and length used for page operations.
  /// A single-segment view starts at the slice offset. A multi-segment view uses
  /// the full first mapping and clips the final segment. A trailing empty segment
  /// at physical EOF needs no mapping, including for an empty file.
  #[cfg(unix)]
  fn mapped_segment(&self, index: usize) -> Result<Option<(&Mmap, usize, usize)>> {
    let mask = (1usize << self.power) - 1;
    let offset = self.start & mask;
    let last = (offset + self.length) >> self.power;
    if index > last {
      return Err(Self::eof());
    }
    let start = if self.single_segment { offset } else { 0 };
    let length = if self.single_segment {
      self.length
    } else if index == last {
      (offset + self.length) & mask
    } else {
      self
        .file
        .segments
        .get((self.start >> self.power) + index)
        .map_or(0, |m| m.len())
    };
    Ok(
      self
        .file
        .segments
        .get((self.start >> self.power) + index)
        .map(|m| (m, start, length)),
    )
  }
  #[inline]
  fn segment(&self, index: usize) -> Option<&[u8]> {
    let mask = (1usize << self.power) - 1;
    let offset = self.start & mask;
    let last = (offset + self.length) >> self.power;
    if index > last {
      return None;
    }
    Some(
      self
        .file
        .segments
        .get((self.start >> self.power) + index)
        .map_or(&[], |m| {
          if self.single_segment {
            &m[offset..offset + self.length]
          } else if index == last {
            // Limit the final mapping to the part visible through this slice.
            &m[..(offset + self.length) & mask]
          } else {
            &m[..]
          }
        }),
    )
  }
  #[inline]
  fn coordinates(&self, pos: usize) -> Result<(usize, usize)> {
    if self.single_segment {
      Ok((0, pos))
    } else {
      let mask = (1usize << self.power) - 1;
      // Check the slice offset addition before extracting the segment index so overflow becomes
      // EOF.
      let absolute = pos.checked_add(self.start & mask).ok_or_else(Self::eof)?;
      Ok((absolute >> self.power, absolute & mask))
    }
  }
  #[cold]
  fn read_byte_boundary(
    file: &MappedFile,
    range: (usize, usize, u32),
    state: &mut SegmentState,
    position: &mut usize,
  ) -> Result<u8> {
    let last = ((range.0 & ((1usize << range.2) - 1)) + range.1) >> range.2;
    loop {
      Self::advance_segment(state);
      if state.index > last {
        return Err(Self::eof());
      }
      let index = state.index;
      Self::load_segment(file, range, state, index)?;
      *position = 0;
      if let Some(value) = state.current_byte(0) {
        *position = 1;
        return Ok(value);
      }
    }
  }
  fn read_scalar<const N: usize>(
    file: &MappedFile,
    range: (usize, usize, u32),
    state: &mut SegmentState,
    position: &mut usize,
  ) -> Result<[u8; N]> {
    if let Some(bytes) = state
      .current_range(*position, N)
      .and_then(|s| s.first_chunk::<N>())
    {
      let bytes = *bytes;
      *position += N;
      return Ok(bytes);
    }
    let mut bytes = [0; N];
    let mut filled = 0;
    while filled < N {
      let segment = state.current_slice();
      if let Some(remaining) = segment.get(*position..)
        && !remaining.is_empty()
      {
        let count = remaining.len().min(N - filled);
        bytes[filled..filled + count].copy_from_slice(&remaining[..count]);
        *position += count;
        filled += count;
      } else {
        // Keep read_byte's directory/EOF transition, including the old loaded
        // segment when advancing beyond the directory fails.
        bytes[filled] = Self::read_byte_boundary(file, range, state, position)?;
        filled += 1;
      }
    }
    Ok(bytes)
  }
  #[cold]
  fn read_scalar_boundary<const N: usize>(&mut self) -> Result<[u8; N]> {
    Self::read_scalar(
      &self.file,
      (self.start, self.length, self.power),
      self.state.get_mut(),
      self.position.get_mut(),
    )
  }
  fn copy(source: &[u8], b: &mut [u8], offset: usize) -> Result<()> {
    let len = source.len();
    let target = b
      .get_mut(offset..)
      .and_then(|s| s.get_mut(..len))
      .ok_or_else(|| LuceneError::illegal_argument("destination range out of bounds"))?;
    target.copy_from_slice(source);
    Ok(())
  }
  #[cold]
  fn get_bytes_crossing(&mut self, len: usize) -> Result<Cow<'_, [u8]>> {
    if self.scratch.len() < len && self.grow_scratch_for_crossing(len)? {
      return Ok(Cow::Borrowed(self.scratch.as_slice()));
    }
    // The current range check already ruled out read_bytes's single-segment path.
    let scratch = &mut self.scratch[..len];
    Self::read_bytes_from_segments(
      &self.file,
      (self.start, self.length, self.power),
      self.state.get_mut(),
      self.position.get_mut(),
      (scratch, 0, len),
    )?;
    Ok(Cow::Borrowed(scratch))
  }

  // Returns true when growing the buffer also completed the read.
  #[cold]
  fn grow_scratch_for_crossing(&mut self, len: usize) -> Result<bool> {
    if len / 2 >= self.scratch.capacity() {
      // For a request of at least 4096 bytes that fits in one chunk’s capacity,
      // fill a substantially larger replacement by appending the bytes directly.
      // Smaller and wider requests use the ordinary scratch-buffer path.
      if len >= 4096 && len <= (1usize << self.power) {
        self.scratch = Vec::with_capacity(len);
        let mut remaining = len;
        loop {
          let state = self.state.get_mut();
          let available = state
            .current
            .len()
            .checked_sub(*self.position.get_mut())
            .ok_or_else(|| {
              LuceneError::array_index_out_of_bounds("source position out of bounds")
            })?;
          let chunk = remaining.min(available);
          self.scratch.extend_from_slice(
            state
              .current_range(*self.position.get_mut(), chunk)
              .ok_or_else(Self::eof)?,
          );
          if remaining <= available {
            *self.position.get_mut() += remaining;
            return Ok(true);
          }
          remaining -= available;
          Self::advance_segment(state);
          let range = (self.start, self.length, self.power);
          let last = ((range.0 & ((1usize << range.2) - 1)) + range.1) >> range.2;
          if state.index > last {
            return Err(Self::eof());
          }
          Self::load_segment(&self.file, range, state, state.index)?;
          *self.position.get_mut() = 0;
        }
      }
      self.scratch = vec![0; len];
    } else {
      self.scratch.resize(len, 0);
    }
    Ok(false)
  }
  #[cold]
  fn read_bytes_from_segments(
    file: &MappedFile,
    range: (usize, usize, u32),
    state: &mut SegmentState,
    position: &mut usize,
    destination: (&mut [u8], usize, usize),
  ) -> Result<()> {
    let (b, mut offset, mut len) = destination;
    loop {
      let source = state
        .current
        .get(*position..)
        .ok_or_else(|| LuceneError::array_index_out_of_bounds("source position out of bounds"))?;
      if len <= source.len() {
        Self::copy(&source[..len], b, offset)?;
        *position += len;
        return Ok(());
      }
      Self::copy(source, b, offset)?;
      len -= source.len();
      offset += source.len();
      Self::advance_segment(state);
      Self::load_segment(file, range, state, state.index)?;
      *position = 0;
    }
  }
}

impl MemorySegmentIndexInput {
  #[cold]
  fn seek_outside_current(&mut self, pos: usize) -> Result<()> {
    let result = if self.single_segment {
      Err(Self::eof())
    } else {
      (|| {
        let (index, offset) = self.coordinates(pos)?;
        if index != self.state.get_mut().index {
          Self::load_segment(
            &self.file,
            (self.start, self.length, self.power),
            self.state.get_mut(),
            index,
          )?;
          // Change the index only after successfully loading the mapping.
          let state = self.state.get_mut();
          state.index = index;
        }
        if offset > self.state.get_mut().current.len() {
          return Err(Self::eof());
        }
        *self.position.get_mut() = offset;
        Ok(())
      })()
    };
    result.map_err(|error| match error.kind() {
      LuceneErrorKind::Eof(_) => LuceneError::eof(format!("seek past EOF (pos={pos}): {self}")),
      _ => error,
    })
  }

  /// Maps `path` in chunks of `1 << chunk_size_power` bytes and uses `resource_desc`
  /// in diagnostics. With `preload`, read one byte every 4096 bytes in each
  /// mapping. Otherwise apply non-default paging advice on Unix. Empty files
  /// require no mapping.
  pub fn new<S>(
    resource_desc: S,
    path: &Path,
    read_advice: ReadAdvice,
    chunk_size_power: u32,
    preload: bool,
  ) -> Result<Self>
  where
    S: Into<String>,
  {
    let resource_desc = resource_desc.into();
    let file =
      File::open(path).map_err(|e| LuceneError::io_with_path(path.display().to_string(), e))?;
    let file_size_u64 = file
      .metadata()
      .map_err(|e| LuceneError::io_with_path(path.display().to_string(), e))?
      .len();
    let length: usize = file_size_u64.try_convert()?;

    if chunk_size_power >= usize::BITS {
      return Err(LuceneError::illegal_argument(format!(
        "chunkSizePower {chunk_size_power} is too large for this platform"
      )));
    }
    if (file_size_u64 >> chunk_size_power) >= i32::MAX as u64 {
      return Err(LuceneError::illegal_argument(format!(
        "File too big for chunk size: {resource_desc}"
      )));
    }

    let chunk_size = 1usize << chunk_size_power;
    #[cfg(unix)]
    let native_access = PosixNativeAccess::new()?;
    #[cfg(not(unix))]
    let _ = read_advice;
    // Only non-empty chunks are mapped; a partial final chunk needs one slot.
    let mut segments = Vec::with_capacity(length.div_ceil(chunk_size));
    let mut start_offset = 0usize;
    while start_offset < length {
      let seg_size = chunk_size.min(length - start_offset);
      let mmap = unsafe {
        MmapOptions::new()
          .offset(start_offset.try_convert()?)
          .len(seg_size)
          .map(&file)
      }
      .map_err(|e| LuceneError::io_with_path(path.display().to_string(), e))?;

      #[cfg(unix)]
      {
        // Normal access is the default. A preload will touch the pages directly.
        if !preload && read_advice != ReadAdvice::Normal {
          native_access
            .madvise(&mmap, &read_advice)
            .map_err(|e| LuceneError::io_with_path(path.display().to_string(), e))?;
        }
      }

      if preload {
        let mut value = 0u8;
        let mut pos = 0usize;
        while pos < mmap.len() {
          value ^= mmap[pos];
          pos += 4096;
        }
        black_box(value);
      }

      segments.push(mmap);
      start_offset += seg_size;
    }

    let last = length >> chunk_size_power;
    let file = Arc::new(MappedFile {
      resource_desc: resource_desc.into_boxed_str(),
      segments: segments.into_boxed_slice(),
      #[cfg(unix)]
      consecutive_prefetch_hit_count: AtomicI32::new(0),
    });
    let power = chunk_size_power;
    let single_segment = last == 0;
    let position = AtomicUsize::new(0);
    let state = Mutex::new(SegmentState::new(&file, (0, length, power)));
    Ok(Self {
      resource_desc_suffix: ResourceDescriptionSuffix::new(),
      file,
      start: 0,
      length,
      power,
      position,
      state,
      single_segment,
      consecutive_prefetch_hit_count: AtomicI32::new(0),
      #[cfg(unix)]
      native_access,
      scratch: Vec::new(),
    })
  }
  fn file_pointer(&self) -> usize {
    if self.single_segment {
      self.position.load(Ordering::Relaxed)
    } else {
      let state = self.state.lock();
      ((state.index << self.power) + self.position.load(Ordering::Relaxed))
        .wrapping_sub(self.start & ((1usize << self.power) - 1))
    }
  }
  fn with_range(
    &self,
    first: usize,
    last: usize,
    offset: usize,
    length: usize,
    suffix: ResourceDescriptionSuffix,
  ) -> Self {
    let single_segment = last == 0;
    let position = AtomicUsize::new(if single_segment { 0 } else { offset });
    let start = (first << self.power) + offset;
    let state = Mutex::new(SegmentState::new(&self.file, (start, length, self.power)));
    Self {
      resource_desc_suffix: suffix,
      file: self.file.clone(),
      start,
      length,
      power: self.power,
      position,
      state,
      single_segment,
      consecutive_prefetch_hit_count: AtomicI32::new(0),
      #[cfg(unix)]
      native_access: self.native_access,
      scratch: Vec::new(),
    }
  }
  // Copy raw bytes without changing their order. Little-endian array reads can
  // use this helper directly. Fixed widths for small ranges and 256-byte copies
  // allow the compiler to inline them.
  #[inline]
  fn copy_bytes(src: &[u8], dst: &mut [u8]) {
    let len = src.len();
    let dst = &mut dst[..len];
    if len <= 80 {
      match len {
        0 => {},
        1 => dst[..1].copy_from_slice(&src[..1]),
        2..=3 => {
          dst[..2].copy_from_slice(&src[..2]);
          dst[len - 2..len].copy_from_slice(&src[len - 2..]);
        },
        4..=7 => {
          dst[..4].copy_from_slice(&src[..4]);
          dst[len - 4..len].copy_from_slice(&src[len - 4..]);
        },
        8..=16 => {
          dst[..8].copy_from_slice(&src[..8]);
          dst[len - 8..len].copy_from_slice(&src[len - 8..]);
        },
        17..=32 => {
          dst[..16].copy_from_slice(&src[..16]);
          dst[len - 16..len].copy_from_slice(&src[len - 16..]);
        },
        _ => {
          dst[..32].copy_from_slice(&src[..32]);
          dst[len - 32..len].copy_from_slice(&src[len - 32..]);
          if len > 64 {
            dst[32..48].copy_from_slice(&src[32..48]);
          }
        },
      }
    } else if len <= 128 {
      dst[..64].copy_from_slice(&src[..64]);
      dst[len - 64..].copy_from_slice(&src[len - 64..]);
    } else if len == 256 {
      dst[..256].copy_from_slice(&src[..256]);
    } else {
      dst.copy_from_slice(src);
    }
  }
  // The three primitive callers use i32/f32 with N=4, or i64 with N=8,
  // and the corresponding from_le_bytes decoder. Pod permits a safe byte view.
  #[cold]
  fn read_array_boundary<T, F, const N: usize>(
    &mut self,
    dst: &mut [T],
    offset: usize,
    len: usize,
    decode: F,
  ) -> Result<()>
  where
    T: wide::bytemuck::Pod,
    F: Fn([u8; N]) -> T,
  {
    CoreHelper::check_from_index_size(offset, len, dst.len())?;
    let mut dst = &mut dst[offset..offset + len];
    while !dst.is_empty() {
      let state = self.state.get_mut();
      let position = self.position.get_mut();
      let segment = state.current_slice();
      let count = (segment.len().saturating_sub(*position) / N).min(dst.len());
      if count == 0 {
        if *position >= segment.len() {
          // A complete element in the next segment does not need byte-wise
          // decoding. Preserve read_byte's order of directory and cursor updates.
          loop {
            Self::advance_segment(state);
            if state.index
              > (((self.start & ((1usize << self.power) - 1)) + self.length) >> self.power)
            {
              return Err(Self::eof());
            }
            let index = state.index;
            Self::load_segment(
              &self.file,
              (self.start, self.length, self.power),
              state,
              index,
            )?;
            *position = 0;
            if !state.current_slice().is_empty() {
              break;
            }
          }
          continue;
        }
        // Only the element crossing the boundary needs scalar fallback. If it
        // fails, earlier complete elements and its partial cursor progress stay.
        let bytes = Self::read_scalar(
          &self.file,
          (self.start, self.length, self.power),
          state,
          position,
        )?;
        dst[0] = decode(bytes);
        dst = &mut dst[1..];
      } else {
        let bytes = &segment[*position..*position + count * N];
        #[cfg(target_endian = "little")]
        {
          let target = wide::bytemuck::cast_slice_mut::<T, u8>(&mut dst[..count]);
          if (65..=128).contains(&bytes.len()) {
            // Copy the first and last 64 bytes. They can overlap, but both
            // stay within the complete elements, including a short i64 tail.
            let tail = bytes.len() - 64;
            target[..64].copy_from_slice(&bytes[..64]);
            target[tail..bytes.len()].copy_from_slice(&bytes[tail..]);
          } else {
            Self::copy_bytes(bytes, target);
          }
        }
        #[cfg(target_endian = "big")]
        for (value, chunk) in dst[..count].iter_mut().zip(bytes.as_chunks::<N>().0) {
          *value = decode(*chunk);
        }
        *position += count * N;
        dst = &mut dst[count..];
      }
    }
    Ok(())
  }
  #[inline]
  fn single_slice(&self) -> &[u8] {
    debug_assert!(self.single_segment);
    // SAFETY: on a Single input, shared methods never replace the current view.
    // All Single cursor/view updates require &mut self, excluding shared reads.
    // The two shared cursor-locking paths are restricted to Multi inputs.
    // The private slice remains backed by the input's Arc<MappedFile> and the
    // returned borrow cannot outlive this input. Reading it needs no mutex.
    unsafe { (&*self.state.data_ptr()).current_slice() }
  }
  #[inline(always)]
  fn read_small_multi<const N: usize, const SPLIT_INT_PAIR: bool>(
    &self,
    pos: usize,
  ) -> Result<[u8; N]> {
    let (index, offset) = self.coordinates(pos)?;
    let tail = self
      .segment(index)
      .and_then(|segment| segment.get(offset..));
    if let Some(bytes) = tail.and_then(|bytes| bytes.first_chunk::<N>()) {
      return Ok(*bytes);
    }
    if SPLIT_INT_PAIR
      && N == 8
      && let Some(first) = tail.filter(|bytes| bytes.len() == 4)
      && let Some(second) = self
        .segment(index + 1)
        .and_then(|bytes| bytes.first_chunk::<4>())
    {
      // For a random-access slice, an i64 split evenly across two mappings
      // can be assembled from two four-byte reads without locking the cursor.
      let mut bytes = [0; N];
      bytes[..4].copy_from_slice(first);
      bytes[4..].copy_from_slice(second);
      return Ok(bytes);
    }
    // A byte cannot span segments, and its absolute EOF leaves the cursor
    // unchanged. Wider reads retain the existing boundary fallback state.
    if N == 1 {
      return Err(Self::eof());
    }
    self.read_absolute_multi(index, offset)
  }
  // Fallback for a multi-byte absolute read spanning a boundary or extending
  // past EOF. An initial index outside the directory fails before locking.
  // Otherwise the fallback updates this input’s cursor as it reads.
  #[cold]
  fn read_absolute_multi<const N: usize>(
    &self,
    index: usize,
    mut position: usize,
  ) -> Result<[u8; N]> {
    let range = (self.start, self.length, self.power);
    let last = ((self.start & ((1usize << self.power) - 1)) + self.length) >> self.power;
    if index > last {
      return Err(Self::eof());
    }
    let mut state = self.state.lock();
    let result = Self::load_segment(&self.file, range, &mut state, index).and_then(|()| {
      state.index = index;
      Self::read_scalar(&self.file, range, &mut state, &mut position)
    });
    // Publish the resulting position even on partial EOF. Do not restore the
    // position that preceded the absolute read.
    self.position.store(position, Ordering::Relaxed);
    result
  }
  #[cfg(unix)]
  fn advise_first<F>(&self, pos: usize, length: usize, advice: F) -> Result<()>
  where
    F: FnOnce(&Mmap, usize, usize) -> std::io::Result<()>,
  {
    CoreHelper::check_from_index_size(pos, length, self.length)?;
    // Compute the advice range in segment-directory coordinates. Unlike
    // multi-segment scalar reads, this calculation adds no first-block offset.
    let index = pos >> self.power;
    let offset = pos & ((1usize << self.power) - 1);
    let Some((map, start, visible)) = self.mapped_segment(index)? else {
      return Ok(());
    };
    if offset > visible {
      return Err(Self::eof());
    }
    // Restrict the request to its intersection with the first segment. A range
    // rarely crosses into the next one, so avoid an extra system call for it.
    let mut length = length.min(visible - offset);
    let mut physical_offset = start + offset;
    // madvise requires a page-aligned start. Include the beginning of the
    // current page if it is part of this view.
    let page = self.native_access.get_page_size();
    let in_page = (map.as_ptr() as usize + physical_offset) % page;
    if in_page <= offset {
      physical_offset -= in_page;
      length += in_page;
    } else {
      // This page begins before the visible range. Skip to the next page.
      let skipped = page - in_page;
      if length <= skipped {
        // The requested range ends in the skipped page.
        return Ok(());
      }
      physical_offset += skipped;
      length -= skipped;
    }
    advice(map, physical_offset, length).map_err(LuceneError::io)
  }
  #[cfg(unix)]
  #[cold]
  fn prefetch_range(&self, pos: usize, len: usize, hit_count: &AtomicI32) -> Result<()> {
    let mut miss = false;
    let result = self.advise_first(pos, len, |map, offset, length| {
      if !self.native_access.is_loaded(map, offset, length)? {
        miss = true;
        map.advise_range(Advice::WillNeed, offset, length)?;
      }
      Ok(())
    });
    if miss {
      // At least one page missed the cache. Start sampling every request again.
      hit_count.store(0, Ordering::Relaxed);
    }
    result
  }
  fn prefetch_impl(&self, pos: usize, len: usize) -> Result<()> {
    #[cfg(unix)]
    {
      CoreHelper::check_from_index_size(pos, len, self.length)?;
      // Whole-file clones share the file’s prefetch counter. Each slice and
      // each clone of a slice starts with its own counter.
      let hit_count = if matches!(
        self.resource_desc_suffix,
        ResourceDescriptionSuffix::Inline { len: 0, .. }
      ) {
        &self.file.consecutive_prefetch_hit_count
      } else {
        &self.consecutive_prefetch_hit_count
      };
      let hits = hit_count.fetch_add(1, Ordering::Relaxed);
      // Check when the previous count is zero or a power of two. A miss
      // resets the count. Long runs of hits need fewer residency probes.
      if !BitUtil::is_zero_or_power_of_two(hits) {
        return Ok(());
      }
      self.prefetch_range(pos, len, hit_count)
    }
    #[cfg(not(unix))]
    {
      let _ = (pos, len);
      Ok(())
    }
  }
}

impl DataInput for MemorySegmentIndexInput {
  #[inline(always)]
  fn read_vint(&mut self) -> Result<i32> {
    let position = self.position.get_mut();
    let state = self.state.get_mut();
    if let Some(bytes) = state
      .current
      .get(*position..)
      .and_then(|bytes| bytes.first_chunk::<4>())
    {
      let packed = u32::from_le_bytes(*bytes);
      let first = packed & 0x7f;
      if packed & 0x80 == 0 {
        *position += 1;
        return Ok(first as i32);
      }
      let second = first | ((packed & 0x7f00) >> 1);
      if packed & 0x8000 == 0 {
        *position += 2;
        return Ok(second as i32);
      }
      if packed & 0x800000 == 0 {
        *position += 3;
        return Ok((second | ((packed & 0x7f0000) >> 2)) as i32);
      }
    }
    super::data_input::read_vint_by_byte(self)
  }

  #[inline]
  fn get_bytes<'a>(&'a mut self, len: usize) -> Result<Cow<'a, [u8]>> {
    let position = *self.position.get_mut();
    let state = self.state.get_mut();
    if state
      .current
      .len()
      .checked_sub(position)
      .is_some_and(|remaining| len <= remaining)
    {
      *self.position.get_mut() += len;
      let state = self.state.get_mut();
      return Ok(Cow::Borrowed(
        &state.current_slice()[position..position + len],
      ));
    }
    // A request at an exhausted mapping may fit wholly in the next visible
    // segment. Keep the ordinary advance/load transition without copying it.
    let next_index = state.index.checked_add(1);
    if position == state.current.len()
      && len > 0
      && !self.single_segment
      && next_index
        .and_then(|index| self.segment(index))
        .is_some_and(|segment| len <= segment.len())
    {
      let state = self.state.get_mut();
      Self::advance_segment(state);
      Self::load_segment(
        &self.file,
        (self.start, self.length, self.power),
        state,
        state.index,
      )?;
      *self.position.get_mut() = len;
      return Ok(Cow::Borrowed(&self.state.get_mut().current_slice()[..len]));
    }
    self.get_bytes_crossing(len)
  }

  #[inline]
  fn read_byte(&mut self) -> Result<u8> {
    if self.single_segment {
      let position = self.position.get_mut();
      let data = self.state.get_mut().current;
      if let Some(value) = data.get(*position).copied() {
        *position += 1;
        return Ok(value);
      }
      return Err(LuceneErrorKind::Eof(self.read_single_scalar_eof()).into());
    }
    let position = self.position.get_mut();
    let state = self.state.get_mut();
    if let Some(value) = state.current.get(*position).copied() {
      *position += 1;
      return Ok(value);
    }
    Self::read_byte_boundary(
      &self.file,
      (self.start, self.length, self.power),
      state,
      position,
    )
  }

  #[inline(always)]
  fn read_bytes(&mut self, b: &mut [u8], offset: usize, len: usize) -> Result<()> {
    let position = self.position.get_mut();
    let state = self.state.get_mut();
    if let Some(remaining) = state.current.len().checked_sub(*position)
      && len <= remaining
      && let Some(target_remaining) = b.len().checked_sub(offset)
      && len <= target_remaining
    {
      let target = &mut b[offset..][..len];
      Self::copy_bytes(&state.current[*position..][..len], target);
      *position += len;
      return Ok(());
    }
    Self::read_bytes_from_segments(
      &self.file,
      (self.start, self.length, self.power),
      self.state.get_mut(),
      self.position.get_mut(),
      (b, offset, len),
    )
  }
  #[inline]
  fn read_short(&mut self) -> Result<i16> {
    let position = self.position.get_mut();
    let segment = self.state.get_mut().current_slice();
    if let Some(bytes) = segment.get(*position..).and_then(|s| s.first_chunk::<2>()) {
      let value = i16::from_le_bytes(*bytes);
      *position += 2;
      return Ok(value);
    }
    if self.single_segment {
      return Err(LuceneErrorKind::Eof(self.read_single_scalar_eof()).into());
    }
    Ok(i16::from_le_bytes(self.read_scalar_boundary::<2>()?))
  }

  #[inline]
  fn read_int(&mut self) -> Result<i32> {
    let position = self.position.get_mut();
    let segment = self.state.get_mut().current_slice();
    if let Some(bytes) = segment.get(*position..).and_then(|s| s.first_chunk::<4>()) {
      let value = i32::from_le_bytes(*bytes);
      *position += 4;
      return Ok(value);
    }
    if self.single_segment {
      return Err(LuceneErrorKind::Eof(self.read_single_scalar_eof()).into());
    }
    Ok(i32::from_le_bytes(self.read_scalar_boundary::<4>()?))
  }

  #[inline]
  fn read_long(&mut self) -> Result<i64> {
    let position = self.position.get_mut();
    let segment = self.state.get_mut().current_slice();
    if let Some(bytes) = segment.get(*position..).and_then(|s| s.first_chunk::<8>()) {
      let value = i64::from_le_bytes(*bytes);
      *position += 8;
      return Ok(value);
    }
    if self.single_segment {
      return Err(LuceneErrorKind::Eof(self.read_single_scalar_eof()).into());
    }
    Ok(i64::from_le_bytes(self.read_scalar_boundary::<8>()?))
  }

  fn read_group_vint(&mut self, dst: &mut [i32], offset: usize) -> Result<()> {
    let state = self.state.get_mut();
    let position = self.position.get_mut();
    let remaining = state.current.len().saturating_sub(*position);
    let pos = *position;
    let len = GroupVIntUtil::read_group_vint_i32_with_reader(self, remaining, pos, dst, offset)?;
    *self.position.get_mut() += len;
    Ok(())
  }
  #[inline]
  fn read_ints(&mut self, dst: &mut [i32], offset: usize, len: usize) -> Result<()> {
    let state = self.state.get_mut();
    let position = self.position.get_mut();
    let Some(byte_len) = len.checked_mul(4) else {
      return Err(LuceneErrorKind::Eof(Self::scalar_eof()).into());
    };
    if let Some(bytes) = state.current_range(*position, byte_len)
      && let Some(target) = dst.get_mut(offset..).and_then(|s| s.get_mut(..len))
    {
      #[cfg(target_endian = "little")]
      Self::copy_bytes(bytes, wide::bytemuck::cast_slice_mut::<i32, u8>(target));
      #[cfg(target_endian = "big")]
      for (value, chunk) in target.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *value = i32::from_le_bytes(*chunk);
      }
      *position += byte_len;
      return Ok(());
    }
    self.read_array_boundary(dst, offset, len, i32::from_le_bytes)
  }

  #[inline]
  fn read_longs(&mut self, dst: &mut [i64], offset: usize, len: usize) -> Result<()> {
    let state = self.state.get_mut();
    let position = self.position.get_mut();
    let Some(byte_len) = len.checked_mul(8) else {
      return Err(LuceneErrorKind::Eof(Self::scalar_eof()).into());
    };
    if let Some(bytes) = state.current_range(*position, byte_len)
      && let Some(target) = dst.get_mut(offset..).and_then(|s| s.get_mut(..len))
    {
      #[cfg(target_endian = "little")]
      Self::copy_bytes(bytes, wide::bytemuck::cast_slice_mut::<i64, u8>(target));
      #[cfg(target_endian = "big")]
      for (value, chunk) in target.iter_mut().zip(bytes.as_chunks::<8>().0) {
        *value = i64::from_le_bytes(*chunk);
      }
      *position += byte_len;
      return Ok(());
    }
    self.read_array_boundary(dst, offset, len, i64::from_le_bytes)
  }

  #[inline]
  fn read_floats(&mut self, dst: &mut [f32], offset: usize, len: usize) -> Result<()> {
    let state = self.state.get_mut();
    let position = self.position.get_mut();
    let Some(byte_len) = len.checked_mul(4) else {
      return Err(LuceneErrorKind::Eof(Self::scalar_eof()).into());
    };
    if let Some(bytes) = state.current_range(*position, byte_len)
      && let Some(target) = dst.get_mut(offset..).and_then(|s| s.get_mut(..len))
    {
      for (value, chunk) in target.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *value = f32::from_le_bytes(*chunk);
      }
      *position += byte_len;
      return Ok(());
    }
    self.read_array_boundary(dst, offset, len, f32::from_le_bytes)
  }

  #[inline]
  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    IndexInput::skip_bytes(self, num_bytes)
  }
}
impl DataInputExt for MemorySegmentIndexInput {
  crate::core::store::data_input_ext::impl_index_input_ext!();
}
impl IntReader for MemorySegmentIndexInput {
  fn read(&mut self, pos: usize) -> Result<i32> {
    // Every input already caches its visible mapping range.
    let state = self.state.get_mut();
    let bytes = state
      .current
      .get(pos..)
      .and_then(|s| s.first_chunk::<4>())
      .ok_or_else(Self::eof)?;
    Ok(i32::from_le_bytes(*bytes))
  }
}
impl Display for MemorySegmentIndexInput {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(&self.file.resource_desc)?;
    let suffix =
      std::str::from_utf8(self.resource_desc_suffix.as_bytes()).map_err(|_| std::fmt::Error)?;
    f.write_str(suffix)
  }
}
impl Display for MemorySegmentRandomAccessInput {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.input.fmt(f)
  }
}
// Mapped inputs retain their backing through Arc. Closing one view does not
// invalidate another; the last owner drops and unmaps the backing.
impl CloseableRef for MemorySegmentIndexInput {}

impl TryClone for MemorySegmentIndexInput {
  /// Shares the immutable mappings and starts an independent cursor at the
  /// current file position.
  fn try_clone(&self) -> Result<Self> {
    let mut clone = self.with_range(
      self.start >> self.power,
      ((self.start & ((1usize << self.power) - 1)) + self.length) >> self.power,
      self.start & ((1usize << self.power) - 1),
      self.length,
      self.resource_desc_suffix.clone(),
    );
    clone.seek(self.get_file_pointer()?)?;
    Ok(clone)
  }
}
impl IndexInput for MemorySegmentIndexInput {
  fn mapped_float_vectors(&self, dimension: usize, count: usize) -> Option<MappedFloatVectors> {
    #[cfg(target_endian = "big")]
    {
      let _ = (dimension, count);
      None
    }
    #[cfg(target_endian = "little")]
    {
      if dimension == 0 || count == 0 {
        return None;
      }
      let length = dimension.checked_mul(count)?.checked_mul(4)?;
      if length != self.length {
        return None;
      }
      let segment = self.start >> self.power;
      let start = self.start & ((1usize << self.power) - 1);
      let bytes = self
        .file
        .segments
        .get(segment)?
        .get(start..start.checked_add(length)?)?;
      wide::bytemuck::try_cast_slice::<u8, f32>(bytes).ok()?;
      Some(MappedFloatVectors {
        file: Arc::clone(&self.file),
        segment,
        start,
        length,
        dimension,
      })
    }
  }

  type IndexInput = Self;
  type RandomAccessSlice = MemorySegmentRandomAccessInput;
  #[inline]
  fn get_file_pointer(&self) -> Result<usize> {
    if self.single_segment {
      return Ok(self.position.load(Ordering::Relaxed));
    }
    Ok(self.file_pointer())
  }
  #[inline]
  fn seek(&mut self, pos: usize) -> Result<()> {
    if self.single_segment {
      if pos <= self.length {
        *self.position.get_mut() = pos;
        return Ok(());
      }
    } else {
      let mask = (1usize << self.power) - 1;
      if let Some(absolute) = pos.checked_add(self.start & mask) {
        let state = self.state.get_mut();
        let offset = absolute & mask;
        if absolute >> self.power == state.index && offset <= state.current.len() {
          *self.position.get_mut() = offset;
          return Ok(());
        }
      }
    }
    self.seek_outside_current(pos)
  }
  #[inline]
  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    if num_bytes < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "num_bytes must be >= 0, got {num_bytes}"
      )));
    }
    let num_bytes: usize = num_bytes.try_convert()?;
    let state = self.state.get_mut();
    let position = self.position.get_mut();
    // Advance within the current segment when the target is strictly inside
    // it. Let seeking handle the exact end, a segment change or a target past EOF.
    if let Some(target) = position.checked_add(num_bytes)
      && target < state.current.len()
    {
      *position = target;
      return Ok(());
    }
    // An exclusive borrow already protects the segment index and position.
    if self.single_segment {
      let target = *position + num_bytes;
      return self.seek(target);
    }
    let position = ((state.index << self.power) + *position)
      .wrapping_sub(self.start & ((1usize << self.power) - 1));
    self.seek_outside_current(position + num_bytes)
  }
  fn length(&self) -> Result<usize> {
    Ok(self.length)
  }
  /// Returns a view of `length` bytes starting at `offset`, positioned at the
  /// beginning of the slice. `description` is appended to the resource description.
  fn slice(&self, description: &str, offset: usize, length: usize) -> Result<Self> {
    if offset
      .checked_add(length)
      .is_none_or(|end| end > self.length)
    {
      return Err(LuceneError::illegal_argument(format!(
        "slice() {description} out of bounds: offset={offset},length={length},fileLength={}: {self}",
        self.length
      )));
    }
    let start = (self.start & ((1usize << self.power) - 1)) + offset;
    let suffix = self.resource_desc_suffix.extend(description)?;
    if self.single_segment {
      return Ok(self.with_range(self.start >> self.power, 0, start, length, suffix));
    }
    let end = start + length;
    let first_index = start >> self.power;
    // Keep the logical trailing segment even when the end falls exactly on
    // a boundary. Its visible length is then zero and needs no extra mapping.
    let last_index = end >> self.power;
    let last = last_index - first_index;
    Ok(self.with_range(
      (self.start >> self.power) + first_index,
      last,
      start & ((1usize << self.power) - 1),
      length,
      suffix,
    ))
  }
  fn slice_with_read_advice(
    &self,
    description: &str,
    offset: usize,
    length: usize,
    advice: &ReadAdvice,
  ) -> Result<Self> {
    let slice = self.slice(description, offset, length)?;
    #[cfg(unix)]
    {
      // On Unix, apply non-normal advice only to the first segment of a slice
      // at least one native page long. For smaller slices the syscall can cost
      // more than it saves and affect other entries sharing a compound-file page.
      if advice != &ReadAdvice::Normal
        && length >= self.native_access.get_page_size()
        && let Some(advice) = self.native_access.map_read_advice(advice)
      {
        slice.advise_first(0, length, |map, offset, length| {
          map.advise_range(advice, offset, length)
        })?;
      }
    }
    #[cfg(not(unix))]
    {
      let _ = advice;
    }
    Ok(slice)
  }
  fn random_access_slice(&self, offset: usize, length: usize) -> Result<Self::RandomAccessSlice> {
    Ok(MemorySegmentRandomAccessInput {
      input: self.slice("randomaccess", offset, length)?,
    })
  }
  fn prefetch(&self, pos: usize, len: usize) -> Result<()> {
    self.prefetch_impl(pos, len)
  }
  fn update_read_advice(&self, advice: ReadAdvice) -> Result<()> {
    #[cfg(unix)]
    {
      if let Some(advice) = self.native_access.map_read_advice(&advice) {
        let mut offset = 0;
        for index in 0..self.count() {
          let len = self.segment(index).ok_or_else(Self::eof)?.len();
          self.advise_first(offset, len, |map, offset, length| {
            map.advise_range(advice, offset, length)
          })?;
          offset += len;
        }
      }
    }
    #[cfg(not(unix))]
    {
      let _ = advice;
    }
    Ok(())
  }
  fn is_loaded(&self) -> Result<Option<bool>> {
    #[cfg(unix)]
    {
      for index in 0..self.count() {
        if let Some((map, start, length)) = self.mapped_segment(index)?
          && !self
            .native_access
            .is_loaded(map, start, length)
            .map_err(LuceneError::io)?
        {
          return Ok(Some(false));
        }
      }
      Ok(Some(true))
    }
    #[cfg(not(unix))]
    {
      Ok(None)
    }
  }
}
impl RandomAccessInput for MemorySegmentIndexInput {
  fn length(&self) -> Result<usize> {
    Ok(self.length)
  }
  #[inline(always)]
  fn read_byte(&self, pos: usize) -> Result<u8> {
    if self.single_segment {
      return self.single_slice().get(pos).copied().ok_or_else(Self::eof);
    }
    Ok(self.read_small_multi::<1, false>(pos)?[0])
  }
  #[inline(always)]
  fn read_short(&self, pos: usize) -> Result<i16> {
    if self.single_segment {
      let data = self.single_slice();
      if let Some(last) = data.len().checked_sub(2)
        && pos <= last
      {
        return Ok(i16::from_le_bytes(
          data[pos..pos + 2].try_into().map_err(|_| Self::eof())?,
        ));
      }
      return Err(Self::eof());
    }
    Ok(i16::from_le_bytes(self.read_small_multi::<2, false>(pos)?))
  }
  #[inline(always)]
  fn read_int(&self, pos: usize) -> Result<i32> {
    if self.single_segment {
      let data = self.single_slice();
      if let Some(last) = data.len().checked_sub(4)
        && pos <= last
      {
        return Ok(i32::from_le_bytes(
          data[pos..pos + 4].try_into().map_err(|_| Self::eof())?,
        ));
      }
      return Err(Self::eof());
    }
    Ok(i32::from_le_bytes(self.read_small_multi::<4, false>(pos)?))
  }
  #[inline(always)]
  fn read_long(&self, pos: usize) -> Result<i64> {
    if self.single_segment {
      let data = self.single_slice();
      if let Some(last) = data.len().checked_sub(8)
        && pos <= last
      {
        return Ok(i64::from_le_bytes(
          data[pos..pos + 8].try_into().map_err(|_| Self::eof())?,
        ));
      }
      return Err(Self::eof());
    }
    Ok(i64::from_le_bytes(self.read_small_multi::<8, false>(pos)?))
  }
  #[inline(always)]
  fn read_bytes(&self, pos: usize, len: usize) -> Result<Cow<'_, [u8]>> {
    if self.single_segment {
      let end = pos.checked_add(len).ok_or_else(Self::eof)?;
      return self
        .single_slice()
        .get(pos..end)
        .map(Cow::Borrowed)
        .ok_or_else(Self::eof);
    }
    if pos.checked_add(len).is_none_or(|end| end > self.length) {
      return Err(Self::eof());
    }
    let (index, offset) = self.coordinates(pos)?;
    let segment = self.segment(index).ok_or_else(Self::eof)?;
    if let Some(bytes) = segment.get(offset..).and_then(|s| s.get(..len)) {
      return Ok(Cow::Borrowed(bytes));
    }
    if let Some(first) = segment.get(offset..)
      && len > first.len()
      && let Some(second) = self
        .segment(index + 1)
        .and_then(|bytes| bytes.get(..len - first.len()))
    {
      let mut bytes = Vec::with_capacity(len);
      bytes.extend_from_slice(first);
      bytes.extend_from_slice(second);
      return Ok(Cow::Owned(bytes));
    }
    let mut bytes = vec![0; len];
    let mut state = SegmentState {
      index,
      current: &[],
    };
    let mut position = offset;
    Self::load_segment(
      &self.file,
      (self.start, self.length, self.power),
      &mut state,
      index,
    )?;
    Self::read_bytes_from_segments(
      &self.file,
      (self.start, self.length, self.power),
      &mut state,
      &mut position,
      (&mut bytes, 0, len),
    )?;
    Ok(Cow::Owned(bytes))
  }
  fn prefetch(&self, pos: usize, len: usize) -> Result<()> {
    self.prefetch_impl(pos, len)
  }
  fn is_loaded(&self) -> Result<Option<bool>> {
    IndexInput::is_loaded(self)
  }
}
impl RandomAccessInput for MemorySegmentRandomAccessInput {
  fn length(&self) -> Result<usize> {
    RandomAccessInput::length(&self.input)
  }
  #[inline(always)]
  fn read_byte(&self, pos: usize) -> Result<u8> {
    RandomAccessInput::read_byte(&self.input, pos)
  }
  #[inline(always)]
  fn read_short(&self, pos: usize) -> Result<i16> {
    RandomAccessInput::read_short(&self.input, pos)
  }
  #[inline(always)]
  fn read_int(&self, pos: usize) -> Result<i32> {
    RandomAccessInput::read_int(&self.input, pos)
  }
  #[inline]
  fn read_long(&self, pos: usize) -> Result<i64> {
    if self.input.single_segment {
      return RandomAccessInput::read_long(&self.input, pos);
    }
    Ok(i64::from_le_bytes(
      self.input.read_small_multi::<8, true>(pos)?,
    ))
  }
  #[inline(always)]
  fn read_bytes(&self, pos: usize, len: usize) -> Result<Cow<'_, [u8]>> {
    RandomAccessInput::read_bytes(&self.input, pos, len)
  }
  fn prefetch(&self, pos: usize, len: usize) -> Result<()> {
    RandomAccessInput::prefetch(&self.input, pos, len)
  }
  fn is_loaded(&self) -> Result<Option<bool>> {
    RandomAccessInput::is_loaded(&self.input)
  }
}
