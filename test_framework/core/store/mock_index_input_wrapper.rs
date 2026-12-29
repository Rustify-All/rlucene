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

use crate::core::store::data_input::DataInput;
use crate::core::store::data_input_ext::DataInputExt;
use crate::core::store::directory::Directory;
use crate::core::store::index_input::{ErasedIndexInput, IndexInput, IndexInputEnum};
use crate::core::store::random_access_input::{BoxRandomAccessInput, RandomAccessInput};
use crate::core::store::read_advice::ReadAdvice;
use crate::core::util::clone::TryClone;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::store::mock_directory_wrapper::MockDirectoryWrapper;
use crate::test_framework::core::util::failure_context::FailurePoint;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, ThreadId};
use std::time::Duration;

static NEXT_HANDLE_ID: AtomicUsize = AtomicUsize::new(0);

/// Wraps an `IndexInput` for `MockDirectoryWrapper` and tracks when it closes.
pub(crate) struct MockIndexInputWrapper<D>
where
  D: Directory,
  D::IndexInput: IndexInput<IndexInput = D::IndexInput>,
{
  dir: MockDirectoryWrapper<D>,
  pub(crate) name: Arc<str>,
  in_: D::IndexInput,
  closed: Arc<AtomicBool>,

  // Clones share the original input's closed flag. Only the original has `None` here.
  parent: Option<Arc<AtomicBool>>,
  confined: bool,
  thread: ThreadId,
  read_advice: Mutex<ReadAdvice>,
  slow_closing: bool,
  pub(crate) handle_id: usize,
}

impl<D> MockIndexInputWrapper<D>
where
  D: Directory,
  D::IndexInput: IndexInput<IndexInput = D::IndexInput>,
{
  /// Wraps `delegate` and records the creating thread for confined reads.
  /// For a clone, `parent` is always the original input's closed flag.
  pub(crate) fn new<T>(
    dir: MockDirectoryWrapper<D>,
    name: T,
    delegate: D::IndexInput,
    parent: Option<Arc<AtomicBool>>,
    read_advice: ReadAdvice,
    confined: bool,
    slow_closing: bool,
  ) -> Self
  where
    T: Into<Arc<str>>,
  {
    Self {
      dir,
      name: name.into(),
      in_: delegate,
      closed: Arc::new(AtomicBool::new(false)),
      parent,
      confined,
      thread: thread::current().id(),
      read_advice: Mutex::new(read_advice),
      slow_closing,
      handle_id: NEXT_HANDLE_ID.fetch_add(1, Ordering::SeqCst),
    }
  }

  fn ensure_open(&self) -> Result<()> {
    // Every read must check both the current handle and the original input.
    if self.closed.load(Ordering::SeqCst) {
      return Err(LuceneError::already_closed("Abusing closed IndexInput!"));
    }
    if self
      .parent
      .as_ref()
      .is_some_and(|parent| parent.load(Ordering::SeqCst))
    {
      return Err(LuceneError::already_closed(
        "Abusing clone of a closed IndexInput!",
      ));
    }
    Ok(())
  }

  fn ensure_accessible(&self) -> Result<()> {
    if self.confined && self.thread != thread::current().id() {
      return Err(LuceneError::illegal_state("Abusing from another thread!"));
    }
    Ok(())
  }

  // A clone of a clone must refer directly to the original's closed state.
  fn original_closed_state(&self) -> Arc<AtomicBool> {
    self
      .parent
      .as_ref()
      .cloned()
      .unwrap_or_else(|| Arc::clone(&self.closed))
  }
}

impl<D> Display for MockIndexInputWrapper<D>
where
  D: Directory,
  D::IndexInput: IndexInput<IndexInput = D::IndexInput>,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "MockIndexInputWrapper({})", self.in_)
  }
}

impl<D> TryClone for MockIndexInputWrapper<D>
where
  D: Directory,
  D::IndexInput: IndexInput<IndexInput = D::IndexInput>,
{
  fn try_clone(&self) -> Result<Self> {
    self.ensure_open()?;
    if self.dir.state.verbose_clone.load(Ordering::SeqCst) {
      eprintln!("clone: {self}");
    }
    // LUCENE-686. Count clones separately from open files until every clone must be closed.
    self
      .dir
      .state
      .input_clone_count
      .fetch_add(1, Ordering::SeqCst);
    Ok(Self::new(
      self.dir.clone(),
      self.name.clone(),
      self.in_.try_clone()?,
      Some(self.original_closed_state()),
      *self.read_advice.lock(),
      self.confined,
      false,
    ))
  }
}

impl<D> CloseableRef for MockIndexInputWrapper<D>
where
  D: Directory,
  D::IndexInput: IndexInput<IndexInput = D::IndexInput>,
{
  fn close(&self) -> Result<()> {
    if self.slow_closing {
      thread::sleep(Duration::from_millis(50));
    }
    if self.closed.swap(true, Ordering::SeqCst) {
      // Pass repeated closes through so they can expose bugs in the underlying input.
      self.in_.close()?;
      return Ok(());
    }

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      // Only original handles are tracked as open files. See LUCENE-686.
      if self.parent.is_none() {
        self.dir.remove_index_input(self.handle_id, &self.name);
      }
      self
        .dir
        .maybe_throw_deterministic_exception(FailurePoint::CloseInput)
    }));
    let close_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.in_.close()));

    match result {
      Err(payload) => std::panic::resume_unwind(payload),
      Ok(Err(error)) => match close_result {
        Ok(close_result) => IOUtils::use_or_suppress_result(Err(error), close_result),
        Err(_) => Err(error),
      },
      Ok(Ok(())) => match close_result {
        Ok(close_result) => close_result,
        Err(payload) => std::panic::resume_unwind(payload),
      },
    }
  }
}

impl<D> Drop for MockIndexInputWrapper<D>
where
  D: Directory,
  D::IndexInput: IndexInput<IndexInput = D::IndexInput>,
{
  fn drop(&mut self) {
    // Clones do not own the input's lifetime. Dropping an unused clone
    // must not close it and consume a deterministic failure in an ignored Result.
    if self.parent.is_none() && !self.closed.load(Ordering::SeqCst) {
      self.slow_closing = false;
      let _ = self.close();
    }
  }
}

impl<D> DataInput for MockIndexInputWrapper<D>
where
  D: Directory<IndexInput: IndexInput<RandomAccessSlice: 'static> + 'static> + 'static,
{
  fn read_byte(&mut self) -> Result<u8> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_byte()
  }

  fn get_bytes(&mut self, len: usize) -> Result<std::borrow::Cow<'_, [u8]>> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.get_bytes(len)
  }

  fn read_bytes(&mut self, b: &mut [u8], offset: usize, len: usize) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_bytes(b, offset, len)
  }

  fn read_bytes_with_buffer(
    &mut self,
    b: &mut [u8],
    offset: usize,
    len: usize,
    use_buffer: bool,
  ) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_bytes_with_buffer(b, offset, len, use_buffer)
  }

  fn read_short(&mut self) -> Result<i16> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_short()
  }

  fn read_int(&mut self) -> Result<i32> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_int()
  }

  fn read_group_vint(&mut self, dst: &mut [i32], offset: usize) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_group_vint(dst, offset)
  }

  fn read_vint(&mut self) -> Result<i32> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_vint()
  }

  fn read_zint(&mut self) -> Result<i32> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_zint()
  }

  fn read_long(&mut self) -> Result<i64> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_long()
  }

  fn read_longs(&mut self, dst: &mut [i64], offset: usize, len: usize) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_longs(dst, offset, len)
  }

  fn read_ints(&mut self, dst: &mut [i32], offset: usize, len: usize) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_ints(dst, offset, len)
  }

  fn read_floats(&mut self, dst: &mut [f32], offset: usize, len: usize) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_floats(dst, offset, len)
  }

  fn read_vlong(&mut self) -> Result<i64> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_vlong()
  }

  fn read_zlong(&mut self) -> Result<i64> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_zlong()
  }

  fn read_string<'a>(&'a mut self) -> Result<std::borrow::Cow<'a, str>> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_string()
  }

  fn read_map_of_strings(&mut self) -> Result<HashMap<String, String>> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_map_of_strings()
  }

  fn read_set_of_strings(&mut self) -> Result<HashSet<String>> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.read_set_of_strings()
  }

  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    DataInput::skip_bytes(&mut self.in_, num_bytes)
  }
}

impl<D> DataInputExt for MockIndexInputWrapper<D>
where
  D: Directory<IndexInput: IndexInput<RandomAccessSlice: 'static> + 'static> + 'static,
{
  crate::core::store::data_input_ext::impl_index_input_ext!();
}

impl<D> IndexInput for MockIndexInputWrapper<D>
where
  D: Directory<IndexInput: IndexInput<RandomAccessSlice: 'static> + 'static> + 'static,
{
  type IndexInput = IndexInputEnum;

  fn get_file_pointer(&self) -> Result<usize> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.get_file_pointer()
  }

  fn seek(&mut self, pos: usize) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.seek(pos)
  }

  fn skip_bytes(&mut self, num_bytes: i64) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    IndexInput::skip_bytes(&mut self.in_, num_bytes)
  }

  fn length(&self) -> Result<usize> {
    self.ensure_open()?;
    self.in_.length()
  }

  fn slice(
    &self,
    slice_description: &str,
    offset: usize,
    length: usize,
  ) -> Result<Self::IndexInput> {
    self.ensure_open()?;
    if self.dir.state.verbose_clone.load(Ordering::SeqCst) {
      eprintln!("slice: {self}");
    }
    self
      .dir
      .state
      .input_clone_count
      .fetch_add(1, Ordering::SeqCst);
    Ok(IndexInputEnum::custom(Self::new(
      self.dir.clone(),
      slice_description,
      self.in_.slice(slice_description, offset, length)?,
      Some(self.original_closed_state()),
      *self.read_advice.lock(),
      self.confined,
      false,
    )))
  }

  fn slice_with_read_advice(
    &self,
    description: &str,
    offset: usize,
    length: usize,
    read_advice: &ReadAdvice,
  ) -> Result<Self::IndexInput> {
    if *self.read_advice.lock() != ReadAdvice::Normal {
      return Err(LuceneError::illegal_state(
        "slice() may only be called with a custom read advice on inputs that have been opened with ReadAdvice::Normal",
      ));
    }
    self.ensure_open()?;
    if self.dir.state.verbose_clone.load(Ordering::SeqCst) {
      eprintln!("slice: {self}");
    }
    self
      .dir
      .state
      .input_clone_count
      .fetch_add(1, Ordering::SeqCst);
    Ok(IndexInputEnum::custom(Self::new(
      self.dir.clone(),
      description,
      self.in_.slice(description, offset, length)?,
      Some(self.original_closed_state()),
      *read_advice,
      self.confined,
      false,
    )))
  }

  type RandomAccessSlice = BoxRandomAccessInput;

  fn random_access_slice(&self, offset: usize, length: usize) -> Result<Self::RandomAccessSlice> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    Ok(Box::new(self.in_.random_access_slice(offset, length)?))
  }

  fn prefetch(&self, pos: usize, len: usize) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    self.in_.prefetch(pos, len)
  }

  fn update_read_advice(&self, read_advice: ReadAdvice) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    *self.read_advice.lock() = read_advice;
    self.in_.update_read_advice(read_advice)
  }

  fn is_loaded(&self) -> Result<Option<bool>> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    IndexInput::is_loaded(&self.in_)
  }
}

impl<D> ErasedIndexInput for MockIndexInputWrapper<D>
where
  D: Directory<IndexInput: IndexInput<RandomAccessSlice: 'static> + 'static> + 'static,
{
  fn try_clone_index_input(&self) -> Result<IndexInputEnum> {
    Ok(IndexInputEnum::custom(self.try_clone()?))
  }
}

impl<D> RandomAccessInput for MockIndexInputWrapper<D>
where
  D: Directory,
  D::IndexInput: IndexInput<IndexInput = D::IndexInput> + RandomAccessInput,
{
  fn length(&self) -> Result<usize> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    RandomAccessInput::length(&self.in_)
  }

  fn read_byte(&self, pos: usize) -> Result<u8> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    RandomAccessInput::read_byte(&self.in_, pos)
  }

  fn read_bytes(&self, pos: usize, len: usize) -> Result<std::borrow::Cow<'_, [u8]>> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    RandomAccessInput::read_bytes(&self.in_, pos, len)
  }

  fn read_short(&self, pos: usize) -> Result<i16> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    RandomAccessInput::read_short(&self.in_, pos)
  }

  fn read_int(&self, pos: usize) -> Result<i32> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    RandomAccessInput::read_int(&self.in_, pos)
  }

  fn read_long(&self, pos: usize) -> Result<i64> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    RandomAccessInput::read_long(&self.in_, pos)
  }

  fn prefetch(&self, pos: usize, len: usize) -> Result<()> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    RandomAccessInput::prefetch(&self.in_, pos, len)
  }

  fn is_loaded(&self) -> Result<Option<bool>> {
    self.ensure_open()?;
    self.ensure_accessible()?;
    RandomAccessInput::is_loaded(&self.in_)
  }
}
