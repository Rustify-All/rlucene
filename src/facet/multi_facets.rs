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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::Number;
use crate::facet::facet_result::FacetResult;
use crate::facet::facets::Facets;
use std::collections::HashMap;

/// Routes explicitly mapped dimensions to their own facets and the rest to an optional default. A
/// lookup without a mapping or default returns an error. Explicit dimensions follow the map’s
/// iteration order.
pub struct MultiFacets<F> {
  dim_to_facets: HashMap<String, F>,
  default_facets: Option<F>,
}

impl<F: Facets> MultiFacets<F> {
  /// Creates a mapping without a default.
  pub fn new(dim_to_facets: HashMap<String, F>) -> Self {
    Self::with_default(dim_to_facets, None)
  }

  /// Uses the default for dimensions outside the map.
  pub fn with_default<D>(dim_to_facets: HashMap<String, F>, default_facets: D) -> Self
  where
    D: Into<Option<F>>,
  {
    Self {
      dim_to_facets,
      default_facets: default_facets.into(),
    }
  }
}

impl<F: Facets> Facets for MultiFacets<F> {
  fn get_all_children(&mut self, dim: &str, path: &[&str]) -> Result<Option<FacetResult>> {
    let facets = self
      .dim_to_facets
      .get_mut(dim)
      .or(self.default_facets.as_mut())
      .ok_or_else(|| LuceneError::illegal_argument(format!("invalid dim \"{dim}\"")))?;
    facets.get_all_children(dim, path)
  }

  fn get_top_children(
    &mut self,
    top_n: i32,
    dim: &str,
    path: &[&str],
  ) -> Result<Option<FacetResult>> {
    Self::validate_top_n(top_n)?;
    let facets = self
      .dim_to_facets
      .get_mut(dim)
      .or(self.default_facets.as_mut())
      .ok_or_else(|| LuceneError::illegal_argument(format!("invalid dim \"{dim}\"")))?;
    facets.get_top_children(top_n, dim, path)
  }

  fn get_specific_value(&mut self, dim: &str, path: &[&str]) -> Result<Number> {
    let facets = self
      .dim_to_facets
      .get_mut(dim)
      .or(self.default_facets.as_mut())
      .ok_or_else(|| LuceneError::illegal_argument(format!("invalid dim \"{dim}\"")))?;
    facets.get_specific_value(dim, path)
  }

  fn get_all_dims(&mut self, top_n: i32) -> Result<Vec<Option<FacetResult>>> {
    Self::validate_top_n(top_n)?;
    let mut results = Vec::with_capacity(self.dim_to_facets.len());

    // First add the specific dimensions' facets.
    for (dim, facets) in &mut self.dim_to_facets {
      results.push(facets.get_top_children(top_n, dim, &[])?);
    }

    if let Some(default_facets) = &mut self.default_facets {
      // Then add all default facets whose dimensions were not already added.
      for result in default_facets.get_all_dims(top_n)? {
        let result =
          result.ok_or_else(|| LuceneError::illegal_state("missing default facet result"))?;
        if !self.dim_to_facets.contains_key(&result.dim) {
          results.push(Some(result));
        }
      }
    }
    Ok(results)
  }
}
