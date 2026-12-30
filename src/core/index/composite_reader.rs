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
use crate::core::index::index_reader::{CompositeReaderContextKind, IndexReader};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::util::error::lucene_error::Result;
use std::rc::Rc;
use std::sync::Arc;

/// An [`IndexReader`] that combines the document ranges of its subreaders.
///
/// Use the composite reader for operations such as retrieving stored fields, term
/// vectors and aggregate statistics. To read postings, use the [`LeafReader`]s
/// in the contexts returned by
/// [`IndexReaderContext::leaves`](crate::core::index::index_reader_context::IndexReaderContext::leaves).
/// Each leaf has its own document IDs relative to its base in the composite reader.
///
/// For an index on disk, [`directory_reader::open`](crate::core::index::directory_reader::open)
/// creates a [`DirectoryReader`](crate::core::index::directory_reader::DirectoryReader)
/// that implements this trait.
///
/// Document IDs are nonnegative and unique within a reader. They can change when
/// documents are added or deleted, so do not use them as persistent identifiers
/// across sessions.
///
/// Shared methods can be called concurrently when the concrete reader is `Sync`.
/// Use a separate application lock for any additional coordination, keeping it
/// independent of reader internals.
pub trait CompositeReader: IndexReader<ContextKind = CompositeReaderContextKind> + Sized {
  type LeafReader: LeafReader + Clone;
  type SubReader: IndexReader;

  /// Returns a slice of the immediate sub-readers in document order. A sub-reader
  /// may itself be composite. To visit all [`LeafReader`]s, use
  /// [`IndexReaderContext::leaves`](crate::core::index::index_reader_context::IndexReaderContext::leaves).
  fn get_sequential_sub_readers(&self) -> &[Self::SubReader];

  #[doc(hidden)]
  fn visit_leaves<F>(&self, visitor: &mut F) -> Result<()>
  where
    F: FnMut(&Self::LeafReader) -> Result<()>;

  fn to_string(&self) -> String {
    String::new()
  }
}

impl<CR> CompositeReader for &CR
where
  CR: CompositeReader,
{
  type LeafReader = CR::LeafReader;
  type SubReader = CR::SubReader;

  fn get_sequential_sub_readers(&self) -> &[Self::SubReader] {
    (**self).get_sequential_sub_readers()
  }

  fn visit_leaves<F>(&self, visitor: &mut F) -> Result<()>
  where
    F: FnMut(&Self::LeafReader) -> Result<()>,
  {
    (**self).visit_leaves(visitor)
  }

  fn to_string(&self) -> String {
    (**self).to_string()
  }
}
impl<CR> CompositeReader for Arc<CR>
where
  CR: CompositeReader,
{
  type LeafReader = CR::LeafReader;
  type SubReader = CR::SubReader;

  fn get_sequential_sub_readers(&self) -> &[Self::SubReader] {
    (**self).get_sequential_sub_readers()
  }

  fn visit_leaves<F>(&self, visitor: &mut F) -> Result<()>
  where
    F: FnMut(&Self::LeafReader) -> Result<()>,
  {
    (**self).visit_leaves(visitor)
  }

  fn to_string(&self) -> String {
    (**self).to_string()
  }
}
impl<CR> CompositeReader for Rc<CR>
where
  CR: CompositeReader,
{
  type LeafReader = CR::LeafReader;
  type SubReader = CR::SubReader;

  fn get_sequential_sub_readers(&self) -> &[Self::SubReader] {
    (**self).get_sequential_sub_readers()
  }

  fn visit_leaves<F>(&self, visitor: &mut F) -> Result<()>
  where
    F: FnMut(&Self::LeafReader) -> Result<()>,
  {
    (**self).visit_leaves(visitor)
  }

  fn to_string(&self) -> String {
    (**self).to_string()
  }
}
