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
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Determines whether results can be cached for a [`LeafReader`](crate::core::index::leaf_reader::LeafReader).
///
/// If results depend only on data that stays fixed for a segment, such as
/// points or postings lists, [`Self::is_cacheable`] can return `Ok(true)`.
///
/// For results based on doc values, use
/// [`DocValues::is_cacheable`](crate::core::index::doc_values::DocValues::is_cacheable).
/// Results for fields with updated doc values cannot be cached per segment.
///
/// Return `Ok(false)` when results depend on data that can change for the
/// same segment, such as global statistics or scores.
pub trait SegmentCacheable<IRC: IndexReaderContext> {
  /// Returns `Ok(true)` if results can be cached for the given leaf.
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool>;
}

impl<IRC, T> SegmentCacheable<IRC> for Arc<T>
where
  IRC: IndexReaderContext,
  T: SegmentCacheable<IRC>,
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.as_ref().is_cacheable(ctx)
  }
}
impl<IRC, T> SegmentCacheable<IRC> for Box<T>
where
  IRC: IndexReaderContext,
  T: SegmentCacheable<IRC> + ?Sized,
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.as_ref().is_cacheable(ctx)
  }
}
