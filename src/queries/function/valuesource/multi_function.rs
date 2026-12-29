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
//! Shared behavior for value sources that wrap several other sources
//! and apply their own logic to the resulting function values.

use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::{FunctionValues, LeafFunctionValues};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};

#[allow(dead_code)] // for quick search
struct MultiFunction;

/// Returns `true` if [`FunctionValues::exists`] holds for every input
/// for `doc`, otherwise `false`.
pub fn all_exists<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<bool> {
  for v in values {
    if !v.exists(doc)? {
      return Ok(false);
    }
  }
  Ok(true)
}

/// Returns `true` if [`FunctionValues::exists`] holds for at least one
/// input for `doc`, otherwise `false`.
pub fn any_exists<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<bool> {
  for v in values {
    if v.exists(doc)? {
      return Ok(true);
    }
  }
  Ok(false)
}

/// Specialization of [`all_exists`] for exactly two arguments. Returns
/// `true` only when both values are present for `doc`. See also [`any_exists`].
pub fn all_exists_two<A: FunctionValues, B: FunctionValues>(
  doc: i32,
  first: &mut A,
  second: &mut B,
) -> Result<bool> {
  Ok(first.exists(doc)? && second.exists(doc)?)
}

/// Specialization of [`any_exists`] for exactly two arguments. Returns
/// `true` when either value is present for `doc`.
pub fn any_exists_two<A: FunctionValues, B: FunctionValues>(
  doc: i32,
  first: &mut A,
  second: &mut B,
) -> Result<bool> {
  Ok(first.exists(doc)? || second.exists(doc)?)
}

pub fn description(name: &str, sources: &[ValueSourceEnum]) -> String {
  format!(
    "{name}({})",
    sources
      .iter()
      .map(ToString::to_string)
      .collect::<Vec<_>>()
      .join(",")
  )
}

/// Collects the per-leaf values that a multi-source function wraps.
// TODO: Choosing a specialized filler for generic values requires the
// value source's type.
pub fn vals_arr<IRC: IndexReaderContext + 'static, SIM: Similarity>(
  sources: &[ValueSourceEnum],
  searcher: &IndexSearcher<IRC, SIM>,
  context: &LeafReaderContext<IRC::LeafReader>,
) -> Result<Vec<LeafFunctionValues<IRC::LeafReader>>> {
  sources
    .iter()
    .map(|source| source.get_values(searcher, context))
    .collect()
}

pub fn to_string<V: FunctionValues>(name: &str, values: &mut [V], doc: i32) -> Result<String> {
  let strings = values
    .iter_mut()
    .map(|v| v.to_string(doc))
    .collect::<Result<Vec<_>>>()?;
  Ok(format!("{name}({})", strings.join(",")))
}
