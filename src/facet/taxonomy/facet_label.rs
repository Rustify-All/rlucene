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
use crate::core::util::{BYTE_BLOCK_SIZE, HashCode};
use std::cmp::Ordering;
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A sequence of string components specifying the hierarchical name of a category.
#[derive(Clone, Debug)]
pub struct FacetLabel {
  /// Subpaths share this array. Only the first `length` components belong to the path.
  pub components: Arc<[String]>,
  /// Number of components in this path.
  pub length: usize,
}

impl FacetLabel {
  // A drill-down term longer than the indexing limit can be silently dropped.
  // Limit the character count to MAX/4 to be on the safe side.
  /// Maximum path length in UTF-16 code units, including separators.
  pub const MAX_CATEGORY_PATH_LENGTH: usize = (BYTE_BLOCK_SIZE as usize - 2) / 4;

  // Used by subpath. Keep the bounds check as a safeguard for Display.
  fn prefix(&self, prefix_len: usize) -> Self {
    debug_assert!(
      prefix_len <= self.components.len(),
      "prefixLen cannot be negative nor larger than the given components' length: prefixLen={prefix_len} components.length={}",
      self.components.len()
    );
    Self {
      components: Arc::clone(&self.components),
      length: prefix_len,
    }
  }

  /// Construct from the given path components. Each component may be a string
  /// slice or an optional slice, with missing and empty labels rejected.
  pub fn new<'a, S>(components: &[S]) -> Result<Self>
  where
    S: Copy + Into<Option<&'a str>>,
  {
    let length = components.len();
    let components = Self::check_components(components.iter().copied().map(Into::into), length)?;
    Ok(Self { length, components })
  }

  /// Construct from a dimension followed by the given path components.
  pub fn with_dim<'a, D, S>(dim: D, path: &[S]) -> Result<Self>
  where
    D: Into<Option<&'a str>>,
    S: Copy + Into<Option<&'a str>>,
  {
    let length = 1 + path.len();
    let components = Self::check_components(
      std::iter::once(dim.into()).chain(path.iter().copied().map(Into::into)),
      length,
    )?;
    Ok(Self { length, components })
  }

  fn check_components<'a, I>(components: I, length: usize) -> Result<Arc<[String]>>
  where
    I: Iterator<Item = Option<&'a str>> + Clone,
  {
    let mut len = 0i64;
    for comp in components.clone() {
      let Some(comp) = comp.filter(|s| !s.is_empty()) else {
        let path = components.map(|s| s.unwrap_or("null")).collect::<Vec<_>>();
        return Err(LuceneError::illegal_argument(format!(
          "empty or null components not allowed: [{}]",
          path.join(", ")
        )));
      };
      len += comp.encode_utf16().count() as i64;
    }
    len += length as i64 - 1; // add separators
    if len > Self::MAX_CATEGORY_PATH_LENGTH as i64 {
      let path = format!("[{}]", components.flatten().collect::<Vec<_>>().join(", "));
      let prefix: Vec<_> = path.encode_utf16().take(30).collect();
      return Err(LuceneError::illegal_argument(format!(
        "category path exceeds maximum allowed path length: max={} len={len} path={}...",
        Self::MAX_CATEGORY_PATH_LENGTH,
        String::from_utf16_lossy(&prefix)
      )));
    }
    // The length-preserving map lets Arc allocate the shared slice directly.
    Ok(
      components
        .map(|s| s.unwrap_or_default().to_owned())
        .collect(),
    )
  }

  /// Compare paths lexicographically by UTF-16 code units within each component. If one path is a
  /// prefix, return the difference in component counts.
  pub fn compare_to(&self, other: &Self) -> i32 {
    let len = self.length.min(other.length);
    for i in 0..len {
      let cmp = self.components[i]
        .encode_utf16()
        .cmp(other.components[i].encode_utf16());
      if cmp.is_lt() {
        return -1; // this is 'before'
      }
      if cmp.is_gt() {
        return 1; // this is 'after'
      }
    }
    // One is a prefix of the other.
    self.length as i32 - other.length as i32
  }
}

impl PartialEq for FacetLabel {
  fn eq(&self, other: &Self) -> bool {
    if self.length != other.length {
      return false;
    }
    // Paths tend to differ near the leaf. Compare equal-length paths from the end.
    for i in (0..self.length).rev() {
      if self.components[i] != other.components[i] {
        return false;
      }
    }
    true
  }
}

impl Eq for FacetLabel {}

impl HashCode for FacetLabel {
  fn hash_code(&self) -> i32 {
    if self.length == 0 {
      return 0;
    }
    let mut hash = self.length as i32;
    for component in &self.components[..self.length] {
      hash = hash
        .wrapping_mul(31)
        .wrapping_add(string_hash_code(component));
    }
    hash
  }
}

impl FacetLabel {
  /// Computes a 64-bit path hash to reduce the risk of undetected collisions in a taxonomy writer
  /// cache keyed by hash.
  pub fn long_hash_code(&self) -> i64 {
    if self.length == 0 {
      return 0;
    }
    let mut hash = self.length as i64;
    for component in &self.components[..self.length] {
      hash = hash
        .wrapping_mul(65599)
        .wrapping_add(i64::from(string_hash_code(component)));
    }
    hash
  }

  /// Return the prefix up to `length` components. Negative or oversized lengths
  /// retain the complete current path.
  pub fn subpath(&self, length: i32) -> Self {
    if length < 0 || length as usize >= self.length {
      self.clone()
    } else {
      self.prefix(length as usize)
    }
  }

  /// Return the last component of the shared array, even for a shorter subpath.
  pub fn last_component(&self) -> Result<&str> {
    self
      .components
      .last()
      .map(String::as_str)
      .ok_or_else(|| LuceneError::unsupported_operation("components is empty"))
  }
}

impl Display for FacetLabel {
  /// Formats just the components belonging to this path, even when the backing array is shared.
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    if self.length == 0 {
      return f.write_str("FacetLabel: []");
    }
    write!(
      f,
      "FacetLabel: [{}]",
      self.components[..self.length].join(", ")
    )
  }
}

pub(in crate::facet) fn string_hash_code(value: &str) -> i32 {
  value.encode_utf16().fold(0i32, |hash, unit| {
    hash.wrapping_mul(31).wrapping_add(i32::from(unit))
  })
}

impl Hash for FacetLabel {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.components[..self.length].hash(state);
  }
}

impl PartialOrd for FacetLabel {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl Ord for FacetLabel {
  fn cmp(&self, other: &Self) -> Ordering {
    self.compare_to(other).cmp(&0)
  }
}
