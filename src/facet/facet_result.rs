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
use crate::core::util::HashCode;
use crate::core::util::number::Number;
use crate::facet::label_and_value::{DisplayNumber, LabelAndValue, number_hash_code};
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};

/// Counts or aggregates for a single dimension.
#[derive(Debug, Clone)]
pub struct FacetResult {
  /// Dimension that was requested.
  pub dim: String,
  /// Path whose children were requested.
  pub path: Vec<String>,
  /// Total for the path, including children outside the top results. A document
  /// with multiple values for the same path counts only once toward its total.
  pub value: Number,
  /// Number of child labels encountered.
  pub child_count: i32,
  /// Child labels and their values.
  pub label_values: Vec<LabelAndValue>,
}

impl FacetResult {
  /// Creates a result for a dimension and path.
  pub fn new<D, V>(
    dim: D,
    path: Vec<String>,
    value: V,
    label_values: Vec<LabelAndValue>,
    child_count: i32,
  ) -> Self
  where
    D: Into<String>,
    V: Into<Number>,
  {
    Self {
      dim: dim.into(),
      path,
      value: value.into(),
      label_values,
      child_count,
    }
  }
}

impl Display for FacetResult {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    writeln!(
      f,
      "dim={} path=[{}] value={} childCount={}",
      self.dim,
      self.path.join(", "),
      DisplayNumber(&self.value),
      self.child_count
    )?;
    for label_value in &self.label_values {
      writeln!(f, "  {label_value}")?;
    }
    Ok(())
  }
}

impl PartialEq for FacetResult {
  fn eq(&self, other: &Self) -> bool {
    self.value == other.value
      && self.child_count == other.child_count
      && self.label_values == other.label_values
  }
}

impl Eq for FacetResult {}

impl HashCode for FacetResult {
  fn hash_code(&self) -> i32 {
    let mut hash_code =
      number_hash_code(&self.value).wrapping_add(31i32.wrapping_mul(self.child_count));
    for label_value in &self.label_values {
      hash_code = label_value
        .hash_code()
        .wrapping_add(31i32.wrapping_mul(hash_code));
    }
    hash_code
  }
}

impl Hash for FacetResult {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.value.hash(state);
    self.child_count.hash(state);
    self.label_values.hash(state);
  }
}
