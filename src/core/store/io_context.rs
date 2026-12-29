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
use std::sync::LazyLock;

use crate::core::store::ReadAdvice;
use crate::core::store::flush_info::FlushInfo;
use crate::core::store::merge_info::MergeInfo;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Default context for normal reads and writes. Use [`IOContext::with_read_advice`]
/// to choose a different access pattern.
///
/// The default is [`ReadAdvice::Random`] unless the environment variable
/// `apache.lucene.store.defaultReadAdvice` selects another pattern.
pub static IO_CONTEXT_DEFAULT: LazyLock<Result<IOContext>> =
  LazyLock::new(|| IOContext::with_read_advice(ReadAdvice::default_read_advice()?));
/// A default context for reads with [`ReadAdvice::Sequential`].
///
/// # Note
/// This context should only be used when the read operations will be performed
/// in the same thread as the thread that opens the underlying storage.
pub static IO_CONTEXT_READ_ONCE: LazyLock<IOContext> = LazyLock::new(|| {
  expect_invariant!(
    IOContext::read_once_io_context(),
    "a default context with fixed sequential read advice is valid",
  )
});
/// Describes the operation and read access pattern for a directory request.
/// Both [`Directory::open_input`](crate::core::store::directory::Directory::open_input)
/// and [`Directory::create_output`](crate::core::store::directory::Directory::create_output)
/// require a reference to a context.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IOContext {
  context: Context,
  read_advice: ReadAdvice,
  merge_info: Option<MergeInfo>,
  flush_info: Option<FlushInfo>,
}

impl IOContext {
  /// Creates a context for the operation in `context` with the specified `read_advice`.
  ///
  /// # Errors
  ///
  /// Returns `IllegalArgument` if either value is missing. [`Context::Merge`]
  /// requires `merge_info` and [`Context::Flush`] requires `flush_info`.
  /// Both operations require [`ReadAdvice::Sequential`].
  pub fn new(
    context: Option<Context>,
    read_advice: Option<ReadAdvice>,
    merge_info: Option<MergeInfo>,
    flush_info: Option<FlushInfo>,
  ) -> Result<IOContext> {
    let context = context
      .ok_or_else(|| LuceneError::illegal_argument("context must not be None".to_string()))?;
    let read_advice = read_advice
      .ok_or_else(|| LuceneError::illegal_argument("read_advice must not be None".to_string()))?;
    if matches!(context, Context::Merge) && merge_info.is_none() {
      return Err(LuceneError::illegal_argument(
        "merge_info must not be None if context is MERGE".to_string(),
      ));
    }
    if matches!(context, Context::Flush) && flush_info.is_none() {
      return Err(LuceneError::illegal_argument(
        "flush_info must not be None if context is FLUSH".to_string(),
      ));
    }
    if (matches!(context, Context::Flush) || matches!(context, Context::Merge))
      && !matches!(read_advice, ReadAdvice::Sequential)
    {
      return Err(LuceneError::illegal_argument(
        "The FLUSH and MERGE contexts must use the SEQUENTIAL read access advice".to_string(),
      ));
    }
    Ok(Self {
      context,
      read_advice,
      merge_info,
      flush_info,
    })
  }

  pub fn get_context(&self) -> &Context {
    &self.context
  }

  pub fn get_read_advice(&self) -> &ReadAdvice {
    &self.read_advice
  }

  pub fn get_merge_info(&self) -> &Option<MergeInfo> {
    &self.merge_info
  }

  pub fn get_flush_info(&self) -> &Option<FlushInfo> {
    &self.flush_info
  }

  /// Creates a default context for reading or writing with the given access pattern.
  pub fn with_read_advice(read_advice: ReadAdvice) -> Result<IOContext> {
    Self::new(Some(Context::Default), Some(read_advice), None, None)
  }

  /// Creates a sequential context for flushing a segment.
  pub fn with_flush(flush_info: FlushInfo) -> Result<IOContext> {
    Self::new(
      Some(Context::Flush),
      Some(ReadAdvice::Sequential),
      None,
      Some(flush_info),
    )
  }
  /// Creates a merge context. Merges read their input segments sequentially.
  pub fn with_merge(merge_info: MergeInfo) -> Result<IOContext> {
    Self::new(
      Some(Context::Merge),
      Some(ReadAdvice::Sequential),
      Some(merge_info),
      None,
    )
  }

  /// Applies `read_advice` to a default context so that search inputs can use
  /// any access pattern. Clones other contexts unchanged to preserve sequential
  /// reads during merges and flushes.
  pub fn with_read_advice_self(&self, read_advice: ReadAdvice) -> Result<IOContext> {
    if matches!(self.context, Context::Default) {
      // TODO: maybe should statically define all types of context
      Self::with_read_advice(read_advice)
    } else {
      Ok(self.clone())
    }
  }
  /// Creates a default context for a single sequential read on the opening thread.
  pub fn read_once_io_context() -> Result<IOContext> {
    Self::with_read_advice(ReadAdvice::Sequential)
  }
}

/// The operation for which a directory is being used.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Context {
  /// Reads and writes associated with a merge.
  Merge,
  /// Writes associated with flushing a segment.
  Flush,
  /// General-purpose reads or writes.
  Default,
}
