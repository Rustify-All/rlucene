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
use std::borrow::Cow;
use std::collections::HashMap;

/// Per-dimension facet configuration. By default a dimension is flat and single-valued, and a
/// count for the entire dimension is optional. Use the same settings for indexing and searching
/// because the index does not store them.
#[derive(Default)]
pub struct FacetsConfig {
  field_types: HashMap<String, DimConfig>,
  default_dim_config: DimConfig,
}

/// Controls drill-down terms. The examples use slashes to show the logical components of
/// `a/foo/bar/baz`. The encoded terms use [`FacetsConfig::DELIM_CHAR`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrillDownTermsIndexing {
  /// Index no drill-down terms, including the full path.
  None,
  /// Index only `a/foo/bar/baz`.
  FullPathOnly,
  /// Index `a/foo`, `a/foo/bar` and `a/foo/bar/baz`, excluding the dimension itself.
  AllPathsNoDim,
  /// Index `a` and `a/foo/bar/baz`, skipping the intermediate subpaths.
  DimensionAndFullPath,
  /// Index the dimension `a` and every prefix through `a/foo/bar/baz`. This is the default.
  All,
}

/// Configuration for a single dimension.
#[derive(Debug, Clone)]
pub struct DimConfig {
  /// Whether this dimension has paths deeper than one component.
  pub hierarchical: bool,
  /// Whether a document may have multiple values for this dimension.
  pub multi_valued: bool,
  /// Whether to compute the count or aggregate for the entire dimension.
  pub require_dim_count: bool,
  /// Terms to index for drill-down.
  pub drill_down_terms_indexing: DrillDownTermsIndexing,
  /// Index field where this dimension's labels are stored.
  pub index_field_name: Cow<'static, str>,
}

impl Default for DimConfig {
  fn default() -> Self {
    FacetsConfig::DEFAULT_DIM_CONFIG
  }
}

impl FacetsConfig {
  /// Field that holds drill-down terms and ordinals as doc values.
  pub const DEFAULT_INDEX_FIELD_NAME: &'static str = "$facets";

  /// Default per-dimension configuration.
  pub const DEFAULT_DIM_CONFIG: DimConfig = DimConfig {
    hierarchical: false,
    multi_valued: false,
    require_dim_count: false,
    drill_down_terms_indexing: DrillDownTermsIndexing::All,
    index_field_name: Cow::Borrowed(Self::DEFAULT_INDEX_FIELD_NAME),
  };

  /// Create a configuration with the standard dimension defaults.
  pub fn new() -> Self {
    Self::default()
  }

  /// Choose a fallback for dimensions whose names may be unknown in advance. For example, treat
  /// unconfigured dimensions as multi-valued. The first setter for a dimension creates a separate
  /// entry from `DimConfig::default()`.
  pub fn with_default_dim_config(default_dim_config: DimConfig) -> Self {
    Self {
      field_types: HashMap::new(),
      default_dim_config,
    }
  }

  // Return the fallback used for dimensions with no explicit entry.
  fn get_default_dim_config(&self) -> &DimConfig {
    &self.default_dim_config
  }

  /// Get the configuration for a dimension, falling back to the default.
  pub fn get_dim_config(&self, dim_name: &str) -> &DimConfig {
    self
      .field_types
      .get(dim_name)
      .unwrap_or_else(|| self.get_default_dim_config())
  }

  /// Whether this dimension has ever been manually configured.
  pub fn is_dim_configured(&self, dim_name: &str) -> bool {
    self.field_types.contains_key(dim_name)
  }

  /// Specify whether the dimension is hierarchical.
  pub fn set_hierarchical(&mut self, dim_name: &str, value: bool) {
    self
      .field_types
      .entry(dim_name.to_owned())
      .or_default()
      .hierarchical = value;
  }

  /// Specify whether a document may have more than one value for this dimension.
  pub fn set_multi_valued(&mut self, dim_name: &str, value: bool) {
    self
      .field_types
      .entry(dim_name.to_owned())
      .or_default()
      .multi_valued = value;
  }

  /// Request accurate counts for the entire dimension at search time.
  pub fn set_require_dim_count(&mut self, dim_name: &str, value: bool) {
    self
      .field_types
      .entry(dim_name.to_owned())
      .or_default()
      .require_dim_count = value;
  }

  /// Specify the index field for the dimension's taxonomy ordinals.
  pub fn set_index_field_name(&mut self, dim_name: &str, index_field_name: &str) {
    self
      .field_types
      .entry(dim_name.to_owned())
      .or_default()
      .index_field_name = Cow::Owned(index_field_name.to_owned());
  }

  /// Specify which drill-down terms are indexed for this dimension.
  pub fn set_drill_down_terms_indexing(
    &mut self,
    dim_name: &str,
    indexing: DrillDownTermsIndexing,
  ) {
    self
      .field_types
      .entry(dim_name.to_owned())
      .or_default()
      .drill_down_terms_indexing = indexing;
  }

  /// Explicitly configured dimensions.
  pub fn get_dim_configs(&self) -> &HashMap<String, DimConfig> {
    &self.field_types
  }

  /// Separates components in a drill-down term. Use [`Self::path_to_string`] when constructing
  /// terms so that reserved characters within labels are escaped.
  pub const DELIM_CHAR: char = '\u{001f}';
  // Escape occurrences of the separator and escape character inside labels.
  const ESCAPE_CHAR: char = '\u{001e}';

  /// Encode a dimension and path as a drill-down term.
  pub fn path_to_string_with_dim<S: AsRef<str>>(dim: &str, path: &[S]) -> Result<String> {
    let mut full_path = Vec::with_capacity(1 + path.len());
    full_path.push(dim);
    full_path.extend(path.iter().map(AsRef::as_ref));
    Self::path_to_string_with_length(&full_path, full_path.len())
  }

  /// Encode a path as a drill-down term.
  pub fn path_to_string<S: AsRef<str>>(path: &[S]) -> Result<String> {
    Self::path_to_string_with_length(path, path.len())
  }

  /// Encode the first `length` components. A zero length produces an empty term. An empty
  /// component or a length greater than the number of components returns an error.
  pub fn path_to_string_with_length<S: AsRef<str>>(path: &[S], length: usize) -> Result<String> {
    if length == 0 {
      return Ok(String::new());
    }
    let mut sb = String::new();
    for i in 0..length {
      let s = path
        .get(i)
        .ok_or_else(|| {
          LuceneError::array_index_out_of_bounds(format!(
            "Index {i} out of bounds for length {}",
            path.len()
          ))
        })?
        .as_ref();
      if s.is_empty() {
        return Err(LuceneError::illegal_argument(
          "each path component must have length > 0 (got: \"\")",
        ));
      }
      for ch in s.chars() {
        if ch == Self::DELIM_CHAR || ch == Self::ESCAPE_CHAR {
          sb.push(Self::ESCAPE_CHAR);
        }
        sb.push(ch);
      }
      sb.push(Self::DELIM_CHAR);
    }
    // Trim off the last delimiter.
    sb.pop();
    Ok(sb)
  }

  /// Recover the original path from an encoded drill-down term.
  pub fn string_to_path(s: &str) -> Vec<String> {
    let mut parts = Vec::new();
    if s.is_empty() {
      return parts;
    }
    let mut buffer = String::new();
    let mut last_escape = false;
    for ch in s.chars() {
      if last_escape {
        buffer.push(ch);
        last_escape = false;
      } else if ch == Self::ESCAPE_CHAR {
        last_escape = true;
      } else if ch == Self::DELIM_CHAR {
        parts.push(std::mem::take(&mut buffer));
      } else {
        buffer.push(ch);
      }
    }
    parts.push(buffer);
    debug_assert!(!last_escape);
    parts
  }
}
