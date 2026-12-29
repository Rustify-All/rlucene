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
use super::multi_float_function::{LeafMultiFloatValues, MultiFloatFunction, MultiFloatValues};
use super::multi_function;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use std::fmt::{self, Display};

/// Returns the maximum of its components.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct MaxFloatFunction {
  sources: Vec<ValueSourceEnum>,
}

impl MaxFloatFunction {
  pub fn new<S: Into<Vec<ValueSourceEnum>>>(sources: S) -> Self {
    Self {
      sources: sources.into(),
    }
  }
}

impl MultiFloatFunction for MaxFloatFunction {
  fn name() -> &'static str {
    "max"
  }

  fn func<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<f32> {
    let mut none_found = true;
    let mut val = f32::NEG_INFINITY;
    for v in values {
      if let Some(value) = v.float_val_if_exists(doc)? {
        none_found = false;
        val = CoreHelper::max_f32(value, val);
      }
    }
    Ok(if none_found { 0.0 } else { val })
  }

  /// Returns `true` if any argument has a value for the document, otherwise
  /// `false`. See [`multi_function::any_exists`].
  fn exists<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<bool> {
    multi_function::any_exists(doc, values)
  }
}

impl ValueSource for MaxFloatFunction {
  type Values<LR: LeafReader> = LeafMultiFloatValues<Self, LR>;

  fn description(&self) -> String {
    multi_function::description(Self::name(), &self.sources)
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(MultiFloatValues::new(multi_function::vals_arr(
      &self.sources,
      searcher,
      context,
    )?))
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    for source in &mut self.sources {
      source.create_weight(searcher)?;
    }
    Ok(())
  }
}

impl Display for MaxFloatFunction {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
