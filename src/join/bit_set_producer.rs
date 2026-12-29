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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::util::bit_set::BitSet;
use crate::core::util::error::lucene_error::Result;

/// A producer of [`BitSet`]s per segment.
pub trait BitSetProducer {
  type BitSet: BitSet;

  /// Produce a bit set matching the expected documents on the given segment.
  /// This may return `None` if no documents match.
  ///
  /// Pass the root that owns `context` (typically an `Arc` to the reader context).
  /// The leaf itself only retains metadata about its root.
  fn get_bit_set<IRC>(
    &self,
    context: &LeafReaderContext<IRC::LeafReader>,
    top_level_context: &IRC,
  ) -> Result<Option<Self::BitSet>>
  where
    IRC: IndexReaderContext + Clone + 'static,
    IndexSearcher<IRC>: Sync;
}
