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
//! Helpers for functions that combine several value sources.

use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::{FunctionValues, LeafFunctionValues};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};

#[allow(dead_code)] // for quick search
struct MultiFunction;

/// Bulk scorers can unpack homogeneous arguments before visiting documents.
#[cfg(not(test))]
pub(super) fn first_if_same_type<V>(values: &[V]) -> Option<&V> {
  let (first, rest) = values.split_first()?;
  let tag = std::mem::discriminant(first);
  rest
    .iter()
    .all(|v| std::mem::discriminant(v) == tag)
    .then_some(first)
}

/// Returns true if all values exist for the given document.
pub fn all_exists<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<bool> {
  for v in values {
    if !v.exists(doc)? {
      return Ok(false);
    }
  }
  Ok(true)
}

/// Returns true if any value exists for the given document.
pub fn any_exists<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<bool> {
  for v in values {
    if v.exists(doc)? {
      return Ok(true);
    }
  }
  Ok(false)
}

/// Two-argument overload of all_exists.
pub fn all_exists_two<A: FunctionValues, B: FunctionValues>(
  doc: i32,
  first: &mut A,
  second: &mut B,
) -> Result<bool> {
  Ok(first.exists(doc)? && second.exists(doc)?)
}

/// Two-argument overload of any_exists.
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
