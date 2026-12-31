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
/// Operations on the live prefix of a term buffer. Deletions return the new length.
pub struct StemmerUtil;
impl StemmerUtil {
  /// Tests whether the first `len` characters of `s` begin with `prefix`.
  pub fn starts_with(s: &[char], len: usize, prefix: &str) -> bool {
    let prefix_len = prefix.chars().count();
    if prefix_len > len {
      return false;
    }
    s[..prefix_len].iter().copied().eq(prefix.chars())
  }

  /// Tests whether the first `len` characters of `s` end with `suffix`.
  pub fn ends_with(s: &[char], len: usize, suffix: &str) -> bool {
    let suffix_len = suffix.chars().count();
    if suffix_len > len {
      return false;
    }
    s[len - suffix_len..len]
      .iter()
      .rev()
      .copied()
      .eq(suffix.chars().rev())
  }

  /// Checks the suffix of the live prefix against a character slice.
  pub fn ends_with_chars(s: &[char], len: usize, suffix: &[char]) -> bool {
    let suffix_len = suffix.len();
    if suffix_len > len {
      return false;
    }
    s[len - suffix_len..len]
      .iter()
      .rev()
      .eq(suffix.iter().rev())
  }

  /// Deletes the character at `pos` in place and returns the new logical length.
  pub fn delete(s: &mut [char], pos: usize, len: usize) -> usize {
    debug_assert!(pos < len);
    // Don't copy if asked to delete the last character.
    if pos < len - 1 {
      s.copy_within(pos + 1..len, pos);
    }
    len - 1
  }
  /// Deletes `n_chars` starting at `pos` in place and returns the new logical length.
  pub fn delete_n(s: &mut [char], pos: usize, len: usize, n_chars: usize) -> usize {
    debug_assert!(pos + n_chars <= len);
    // Deleting a suffix requires no copy.
    if pos + n_chars < len {
      s.copy_within(pos + n_chars..len, pos);
    }
    len - n_chars
  }
}
