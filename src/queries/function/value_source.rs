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
  type Values<LR: LeafReader>: FunctionValues;

  /// Gets the values for this reader. Values must be consumed in nondecreasing
  /// document ID order. Call this method again to restart iteration.
  fn get_values<LR: LeafReader + 'static>(
    &self,
    reader_context: &LeafReaderContext<LR>,
  ) -> Result<Self::Values<LR>>;

  /// Describes the field for use in [`FunctionValues::explain`].
  /// [`Display`] should use the same description.
  fn description(&self) -> String;

  /// Prepare this weight's private copy of the source and its children.
  /// Reader-dependent statistics belong to the weight and are excluded from query equality.
  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    Ok(())
  }
}
