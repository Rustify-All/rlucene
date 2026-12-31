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

/// Common operations for all facets implementations.
pub trait Facets {
  /// Returns all non-zero children in unspecified order, or `None` for an
  /// unknown dimension or path.
  fn get_all_children(&mut self, dim: &str, path: &[&str]) -> Result<Option<FacetResult>>;

  /// Returns the top children, or `None` for an unknown dimension or path.
  fn get_top_children(
    &mut self,
    top_n: i32,
    dim: &str,
    path: &[&str],
  ) -> Result<Option<FacetResult>>;

  /// Returns the count or aggregate for a path, or -1 if the path is missing.
  fn get_specific_value(&mut self, dim: &str, path: &[&str]) -> Result<Number>;

  /// Returns up to `top_n` labels per dimension with hits, normally ordered by decreasing
  /// dimension count. This is useful for sparse data where different document types have
  /// different dimensions. Explicit mappings in [`MultiFacets`](super::MultiFacets) retain their
  /// own order and can include missing results.
  fn get_all_dims(&mut self, top_n: i32) -> Result<Vec<Option<FacetResult>>>;

  /// Returns at most `top_n_dims` results with up to `top_n_children` labels each. The default
  /// takes a prefix of [`Self::get_all_dims`]. Configure dimension counts for accurate ranking.
  /// Implementations can avoid computing dimensions outside that prefix.
  fn get_top_dims(
    &mut self,
    top_n_dims: i32,
    top_n_children: i32,
  ) -> Result<Vec<Option<FacetResult>>> {
    let mut all_results = self.get_all_dims(top_n_children)?;
    let limit = usize::try_from(top_n_dims).map_err(|_| {
      LuceneError::illegal_argument(format!("fromIndex(0) > toIndex({top_n_dims})"))
    })?;
    all_results.truncate(limit);
    Ok(all_results)
  }

  /// Checks that the child limit for top children and all dimensions is positive. Returns an
  /// invalid-argument error otherwise.
  fn validate_top_n(top_n: i32) -> Result<()>
  where
    Self: Sized,
  {
    if top_n <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "topN must be > 0 (got: {top_n})"
      )));
    }
    Ok(())
  }
}

// A map can borrow different facet implementations for individual dimensions.
impl<F: Facets + ?Sized> Facets for &mut F {
  fn get_all_children(&mut self, dim: &str, path: &[&str]) -> Result<Option<FacetResult>> {
    (**self).get_all_children(dim, path)
  }

  fn get_top_children(
    &mut self,
    top_n: i32,
    dim: &str,
    path: &[&str],
  ) -> Result<Option<FacetResult>> {
    (**self).get_top_children(top_n, dim, path)
  }

  fn get_specific_value(&mut self, dim: &str, path: &[&str]) -> Result<Number> {
    (**self).get_specific_value(dim, path)
  }

  fn get_all_dims(&mut self, top_n: i32) -> Result<Vec<Option<FacetResult>>> {
    (**self).get_all_dims(top_n)
  }

  fn get_top_dims(
    &mut self,
    top_n_dims: i32,
    top_n_children: i32,
  ) -> Result<Vec<Option<FacetResult>>> {
    (**self).get_top_dims(top_n_dims, top_n_children)
  }
}
