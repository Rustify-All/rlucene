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
use crate::core::analysis::char_array_map::{CharArrayMap, empty_map};
use std::fmt::{Display, Formatter};

/// A set that stores strings as character arrays in a hash table.
///
/// Tests character slices directly without first constructing a string.
/// This specialized set supports clearing for reuse, but offers no removal
/// of individual elements or table shrinking operation. A clone preserves
/// the original case sensitivity. A shared borrow provides a read-only view.
///
/// [`Self::add_any`] and [`Self::contains_key_any`] use a value's `Display`
/// representation. The underlying keys are character buffers.
#[derive(Clone)]
pub struct CharArraySet {
  map: CharArrayMap<()>,
}
impl CharArraySet {
  /// Creates an empty set. Membership is case-sensitive unless `ignore` is true.
  pub fn new(ignore: bool) -> Self {
    CharArraySet {
      map: CharArrayMap::new(ignore),
    }
  }
  /// Takes ownership of the map and uses its keys as set members,
  /// preserving its case sensitivity.
  pub fn from_map(map: CharArrayMap<()>) -> CharArraySet {
    CharArraySet { map }
  }
  /// Returns an empty, case-sensitive set.
  pub fn empty_set() -> CharArraySet {
    Self::from_map(empty_map())
  }
  /// Adds the supplied collection of strings using this set's case sensitivity.
  pub fn add_all<I>(&mut self, iter: I)
  where
    I: IntoIterator,
    I::Item: AsRef<str>,
  {
    for s in iter {
      self.add_str(s.as_ref());
    }
  }
  /// Clears all entries so the set can be reused.
  pub fn clear(&mut self) {
    self.map.clear();
  }
  /// Returns whether the `len` characters of `key` starting at `off` are in the set.
  pub fn contains_key(&self, key: &[char], off: usize, len: usize) -> bool {
    self.map.contains_key(key, off, len)
  }
  /// Returns whether the string is in the set.
  pub fn contains_key_str(&self, key: &str) -> bool {
    self.map.contains_key_str(key)
  }
  pub fn contains_key_any<T>(&self, key: &T) -> bool
  where
    T: Display,
  {
    self.map.contains_key_any(key)
  }

  /// Copies a character slice into the set, lowercasing the copy when
  /// case is ignored. Returns `None` for a new member or `Some(())` if it
  /// was already present.
  pub fn add(&mut self, key: &[char]) -> Option<()> {
    self.map.put(key, ())
  }
  /// Adds a string using the set's case sensitivity. Returns `None` for a
  /// new member or `Some(())` if it was already present.
  pub fn add_str(&mut self, key: &str) -> Option<()> {
    self.map.put_str(key, ())
  }
  pub fn add_any<T>(&mut self, key: &T) -> Option<()>
  where
    T: Display,
  {
    self.map.put_any(key, ())
  }
  pub fn get(&self, key: &[char]) -> Option<&()> {
    debug_assert!(key.len() <= i32::MAX as usize);
    self.map.get(key, 0, key.len())
  }
  pub fn get_str(&self, key: &str) -> Option<&()> {
    self.map.get_str(key)
  }
  pub fn get_any<T>(&self, key: &T) -> Option<&()>
  where
    T: Display,
  {
    self.map.get_any(key)
  }
  /// Borrows the character slices stored in this set.
  pub fn iter(&self) -> impl Iterator<Item = &[char]> {
    self.map.original_keys()
  }

  pub fn size(&self) -> usize {
    self.map.size()
  }
}

impl Display for CharArraySet {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "[")?;
    let mut first = true;
    // Iterate the underlying map's keys directly to avoid recursion.
    for key in self.map.original_keys() {
      if !first {
        write!(f, ", ")?;
      }
      first = false;
      for ch in key {
        write!(f, "{ch}")?;
      }
    }
    write!(f, "]")
  }
}
