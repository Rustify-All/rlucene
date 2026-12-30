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
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};

/// A map that stores string keys as character arrays in a hash table.
///
/// Optimized for looking up character slices without first converting them
/// to strings. This specialized map supports clearing for reuse, but offers
/// no individual removal or table shrinking operation. Cloning the map
/// preserves its case sensitivity.
#[derive(Clone)]
pub struct CharArrayMap<T> {
  ignore: bool,
  map: HashMap<Vec<char>, T>,
}
impl<T> CharArrayMap<T> {
  /// Creates an empty map. Keys are case-sensitive unless `ignore` is true.
  pub fn new(ignore: bool) -> Self {
    CharArrayMap {
      ignore,
      map: HashMap::new(),
    }
  }
  fn put_all_with<I, K, F>(&mut self, v: I, mut key_fn: F)
  where
    I: IntoIterator<Item = (K, T)>,
    F: FnMut(K) -> Vec<char>,
  {
    for (k, val) in v {
      let key = key_fn(k);
      self.put(key, val);
    }
  }

  /// Inserts owned character keys from a map, array, or iterator.
  pub fn put_all<I>(&mut self, v: I)
  where
    I: IntoIterator<Item = (Vec<char>, T)>,
  {
    self.put_all_with(v, |k| k);
  }

  /// Inserts string keys from a map, array, or iterator.
  pub fn put_all_str<I, K>(&mut self, v: I)
  where
    I: IntoIterator<Item = (K, T)>,
    K: AsRef<str>,
  {
    self.put_all_with(v, |k| k.as_ref().chars().collect());
  }

  /// Consumes the entries and stores each value under its key's
  /// `Display` representation, using this map's case sensitivity.
  pub fn put_all_any<I, V>(&mut self, v: I)
  where
    I: IntoIterator<Item = (V, T)>,
    V: Display,
  {
    self.put_all_with(v, |k| k.to_string().chars().collect());
  }
  /// Clears all entries so the map can be reused.
  pub fn clear(&mut self) {
    self.map.clear();
  }
  /// Returns whether the `len` characters of `key` starting at `off` form a key.
  pub fn contains_key(&self, key: &[char], off: usize, len: usize) -> bool {
    let slice = &key[off..off + len];
    self.with_lookup_key(slice, |key| self.map.contains_key(key))
  }
  /// Returns whether the string is a key in the map.
  pub fn contains_key_str(&self, key: &str) -> bool {
    self.with_str_key(key, |chars| {
      debug_assert!(chars.len() <= i32::MAX as usize);
      self.map.contains_key(chars)
    })
  }
  /// Checks for the string representation of `key`.
  pub fn contains_key_any<V>(&self, key: &V) -> bool
  where
    V: Display,
  {
    let chars = key.to_string();
    self.contains_key_str(&chars)
  }

  /// Adds the mapping. Case-insensitive insertion may lowercase an owned
  /// buffer in place. The map takes ownership of the stored key so callers
  /// cannot subsequently modify it. Borrowed keys are copied.
  pub fn put<'a, K>(&mut self, key: K, val: T) -> Option<T>
  where
    K: Into<Cow<'a, [char]>>,
  {
    let chars = match key.into() {
      Cow::Owned(chars) => norm_owned(self.ignore, chars),
      Cow::Borrowed(chars) if self.ignore => chars.iter().map(lowercase).collect(),
      Cow::Borrowed(chars) => chars.to_vec(),
    };
    self.map.insert(chars, val)
  }
  /// Adds a mapping for the given string.
  pub fn put_str(&mut self, key: &str, val: T) -> Option<T> {
    let key: Vec<char> = key.chars().collect();
    self.put(key, val)
  }
  /// Adds a mapping for the string representation of `key`.
  pub fn put_any<V>(&mut self, key: &V, val: T) -> Option<T>
  where
    V: Display,
  {
    let key: Vec<char> = key.to_string().chars().collect();
    self.put(key, val)
  }
  /// Returns the value mapped to the `len` characters starting at `off`.
  pub fn get(&self, key: &[char], off: usize, len: usize) -> Option<&T> {
    let slice = &key[off..off + len];
    self.with_lookup_key(slice, |key| self.map.get(key))
  }
  /// Returns the value mapped to the characters of `key`.
  pub fn get_str(&self, key: &str) -> Option<&T> {
    self.with_str_key(key, |chars| self.map.get(chars))
  }

  fn with_str_key<R>(&self, key: &str, lookup: impl FnOnce(&[char]) -> R) -> R {
    // Look up short keys in the stack buffer. If the string has more
    // than 32 characters, keep this normalized prefix and convert only
    // the remaining characters into the growable buffer.
    let mut scratch = ['\0'; 32];
    let mut chars = key.chars();
    let normalize = |c| if self.ignore { lowercase(&c) } else { c };
    for (len, slot) in scratch.iter_mut().enumerate() {
      let Some(ch) = chars.next() else {
        return lookup(&scratch[..len]);
      };
      *slot = normalize(ch);
    }
    if chars.as_str().is_empty() {
      return lookup(&scratch);
    }
    let mut owned = Vec::with_capacity(scratch.len() + chars.size_hint().0);
    owned.extend_from_slice(&scratch);
    owned.extend(chars.map(normalize));
    lookup(&owned)
  }
  fn with_lookup_key<R>(&self, key: &[char], lookup: impl FnOnce(&[char]) -> R) -> R {
    if !self.ignore {
      return lookup(key);
    }
    if key.len() <= 32 {
      let Some(first_change) = key.iter().position(|ch| lowercase(ch) != *ch) else {
        return lookup(key);
      };
      let mut chars = ['\0'; 32];
      chars[..first_change].copy_from_slice(&key[..first_change]);
      for (out, ch) in chars[first_change..].iter_mut().zip(&key[first_change..]) {
        *out = lowercase(ch);
      }
      lookup(&chars[..key.len()])
    } else {
      lookup(norm(true, key).as_ref())
    }
  }

  pub fn get_any<V>(&self, key: &V) -> Option<&T>
  where
    V: Display,
  {
    let key = key.to_string();
    self.get_str(&key)
  }
  pub fn size(&self) -> usize {
    self.map.len()
  }
  /// Gives `CharArraySet` direct access to the keys to avoid recursive iteration.
  pub(crate) fn original_keys(&self) -> impl Iterator<Item = &[char]> {
    self.map.keys().map(Vec::as_slice)
  }
  /// Iterates efficiently over character buffers and their associated values.
  /// Keys must remain immutable, but the value for each key can be replaced.
  /// Copy a key before inserting it into a map with different case sensitivity.
  pub fn entry_iter(&mut self) -> impl Iterator<Item = (&Vec<char>, &mut T)> {
    self.map.iter_mut()
  }
  pub fn is_empty(&self) -> bool {
    self.map.is_empty()
  }
}
impl<T> Display for CharArrayMap<T>
where
  T: Display,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{{")?;
    let mut first = true;
    for (k, v) in &self.map {
      if !first {
        write!(f, ", ")?;
      }
      first = false;
      for ch in k {
        write!(f, "{ch}")?;
      }
      write!(f, "={v}")?;
    }
    write!(f, "}}")
  }
}
fn lowercase(c: &char) -> char {
  // Match Lucene's single-code-point lowercase mapping (U+0130 becomes 'i').
  if *c < '\u{C0}' {
    c.to_ascii_lowercase()
  } else {
    c.to_lowercase().next().unwrap_or(*c)
  }
}
fn norm_owned(ignore: bool, mut key: Vec<char>) -> Vec<char> {
  if ignore {
    let mut changed = false;
    for c in &mut key {
      let lower = lowercase(c);
      if lower != *c {
        *c = lower;
        changed = true;
      }
    }
    if changed {
      // Trim spare capacity after folding, as when collecting the changed
      // characters into a fresh key buffer.
      key.shrink_to_fit();
    }
  }
  key
}
fn norm(ignore: bool, s: &[char]) -> Cow<'_, [char]> {
  let lowercased = || s.iter().map(lowercase);
  if ignore && !s.iter().copied().eq(lowercased()) {
    Cow::Owned(lowercased().collect())
  } else {
    Cow::Borrowed(s)
  }
}
/// Returns an empty, case-sensitive map. Borrow it immutably for read-only use.
pub fn empty_map() -> CharArrayMap<()> {
  CharArrayMap::new(false)
}
