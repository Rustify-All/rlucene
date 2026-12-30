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
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::leaf_reader::{
  LRNormNumericDocValues, LRNumericDocValues, LRSortedNumericDocValues, LRSortedSetDocValues,
  LeafReader,
};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Associates a reader with its position and identity in a reader context tree.
pub trait IndexReaderContext {
  type IndexReader: IndexReader;
  /// Borrows the reader represented by this context.
  fn reader(&self) -> &Self::IndexReader;
  type LeafReader: LeafReader;
  /// Borrows the leaves for this context. A composite context returns its flat
  /// leaf list. A leaf context returns a one-element slice containing itself,
  /// including when reached through a composite reader.
  fn leaves(&self) -> Result<&[LeafReaderContext<Self::LeafReader>]>;

  fn base(&self) -> &IndexReaderContextBase;
}
#[derive(Clone)]
pub struct IndexReaderContextBase {
  /// Top-level flag supplied at construction. The current builder also sets it
  /// on individual leaves of a composite reader.
  pub is_top_level: bool,

  /// Document base supplied by the parent builder, or zero for a root.
  pub doc_base_in_parent: usize,

  /// Ordinal supplied at construction. The flat composite builder passes zero
  /// here and stores the leaf index in [`LeafReaderContext::ord`].
  pub ord_in_parent: i32,
  // A unique context identity that keeps no segment references alive.
  pub identity: Identity,
}

impl IndexReaderContextBase {
  pub fn new(is_top_level: bool, ord_in_parent: i32, doc_base_in_parent: usize) -> Self {
    Self {
      is_top_level,
      doc_base_in_parent,
      ord_in_parent,
      identity: Identity::new(),
    }
  }

  /// Borrows the unique identity of this context. Cloning the identity keeps
  /// neither the context nor its index reader alive. This API is experimental.
  pub fn id(&self) -> &Identity {
    &self.identity
  }
}
pub type IRCLeafReader<IRC> = <IRC as IndexReaderContext>::LeafReader;
pub type IRCLeafReaderCacheHelper<IRC> = <IRCLeafReader<IRC> as LeafReader>::CacheHelper;
pub type IRCSSDV<IRC> = LRSortedSetDocValues<IRCLeafReader<IRC>>;
pub type IRCNDV<IRC> = LRNumericDocValues<IRCLeafReader<IRC>>;
pub type IRCNormNDV<IRC> = LRNormNumericDocValues<IRCLeafReader<IRC>>;
pub type IRCSNDV<IRC> = LRSortedNumericDocValues<IRCLeafReader<IRC>>;

impl<IRC> IndexReaderContext for Arc<IRC>
where
  IRC: IndexReaderContext,
{
  type IndexReader = IRC::IndexReader;

  fn reader(&self) -> &Self::IndexReader {
    (**self).reader()
  }

  type LeafReader = IRC::LeafReader;

  fn leaves(&self) -> Result<&[LeafReaderContext<Self::LeafReader>]> {
    (**self).leaves()
  }

  fn base(&self) -> &IndexReaderContextBase {
    (**self).base()
  }
}
