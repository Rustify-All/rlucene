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
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::FunctionValues;
use std::fmt::Display;
use std::hash::Hash;

/// Instantiates [`FunctionValues`] for a particular reader.
/// Often used when creating a `FunctionQuery`.
pub trait ValueSource: Display + Eq + Hash {
  /// Per-search state shared by [`Self::create_weight`] and [`Self::get_values`].
  type Context;
  type Values<LR: LeafReader>: FunctionValues;

  /// Gets the values for this reader and the context previously passed to
  /// [`Self::create_weight`]. Values must be consumed in nondecreasing document
  /// ID order. Call this method again to restart iteration.
  fn get_values<LR: LeafReader>(
    &self,
    context: Option<&Self::Context>,
    reader_context: &LeafReaderContext<LR>,
  ) -> Result<Self::Values<LR>>;

  /// Describes the field for use in [`FunctionValues::explain`].
  /// [`Display`] should use the same description.
  fn description(&self) -> String;

  /// Implementations should propagate this call to their child value sources,
  /// which may store weight information in the context. The same context is
  /// passed to [`Self::get_values`], where they can retrieve that information.
  fn create_weight<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _context: &mut Self::Context,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    Ok(())
  }
}
