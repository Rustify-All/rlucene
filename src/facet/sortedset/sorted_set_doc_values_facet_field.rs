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
use crate::core::document::field::{Field, FieldDataEnum};
use crate::core::document::field_type::FieldType;
use crate::core::index::index_options::IndexOptions;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::facet::{FacetField, FacetsConfig};
use std::fmt::{self, Display, Formatter};
use std::sync::LazyLock;

/// Field type used before the facet field is processed for indexing.
pub static TYPE: LazyLock<FieldType> = LazyLock::new(|| {
  // The placeholder is converted to doc values before indexing. Its index options do not describe
  // the resulting index field.
  let mut field_type = FieldType::new();
  expect_invariant!(
    field_type.set_index_options(IndexOptions::DocsAndFreqsAndPositions),
    "a new facet field type is unfrozen"
  );
  field_type.freeze();
  field_type
});

/// Add one placeholder per facet label to represent the dimension and path using sorted-set doc
/// values.
pub struct SortedSetDocValuesFacetField {
  pub(in crate::facet) parent_field: Field<&'static FieldType>,
  /// Dimension.
  pub dim: String,
  /// Path within the dimension.
  pub path: Vec<String>,
}

impl SortedSetDocValuesFacetField {
  /// Create a sorted-set facet field with a nonempty path.
  pub fn new<'a, D, S>(dim: D, path: &[S]) -> Result<Self>
  where
    D: Into<Option<&'a str>>,
    S: Copy + Into<Option<&'a str>>,
  {
    let parent_field = Field::new("dummy", FieldDataEnum::Dummy(()), &*TYPE);
    let mut labels = Vec::with_capacity(path.len());
    for &label in path {
      labels.push(FacetField::verify_label(label)?.to_owned());
    }
    let dim = FacetField::verify_label(dim)?;
    if path.is_empty() {
      return Err(LuceneError::illegal_argument(
        "path must have at least one element",
      ));
    }
    Ok(Self {
      parent_field,
      dim: dim.to_owned(),
      path: labels,
    })
  }
}

impl Display for SortedSetDocValuesFacetField {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "SortedSetDocValuesFacetField(dim={} path={})",
      self.dim,
      FacetsConfig::path_to_string(&self.path).map_err(|_| fmt::Error)?
    )
  }
}
