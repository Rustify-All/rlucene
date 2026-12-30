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
use crate::core::util::error::lucene_error::Result;

pub(crate) fn base36(value: i64, digits: &mut [u8; 14]) -> &str {
  format_radix(value.unsigned_abs(), value < 0, 36, digits)
}

pub(crate) fn decimal_suffix(value: i32, digits: &mut [u8; 14]) -> &str {
  format_radix(u64::from(value.unsigned_abs()), value < 0, 10, digits)
}

fn format_radix(mut magnitude: u64, negative: bool, radix: u64, digits: &mut [u8; 14]) -> &str {
  const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
  let mut start = digits.len();
  loop {
    start -= 1;
    digits[start] = ALPHABET[(magnitude % radix) as usize];
    magnitude /= radix;
    if magnitude == 0 {
      break;
    }
  }
  if negative {
    start -= 1;
    digits[start] = b'-';
  }
  expect_invariant!(
    std::str::from_utf8(&digits[start..]),
    "integer digits are ASCII"
  )
}

/// Internal names and helpers for index files. Use
/// [`matches_extension`](Self::matches_extension) to test extensions and
/// [`file_name_from_generation`](Self::file_name_from_generation) or
/// [`segment_file_name`](Self::segment_file_name) to build names. Individual
/// [`codecs`](crate::core::codecs::Codec) define their own file extensions.
pub struct IndexFileNames;

impl IndexFileNames {
  /// Base name of a committed segment list.
  pub const SEGMENTS: &'static str = "segments";
  /// Base name of a segment list awaiting commit.
  pub const PENDING_SEGMENTS: &'static str = "pending_segments";
  /// Builds a file name for the supplied generation. Pass `-1` for no file
  /// (`None`) or `0` for the base name without a generation suffix. A positive
  /// generation appends an underscore and its lowercase base-36 digits.
  /// A nonempty `ext` adds a dot and the extension to either form. Supply the
  /// extension without a leading dot.
  pub fn file_name_from_generation(base: &str, ext: &str, gen_: i64) -> Option<String> {
    if gen_ == -1 {
      return None;
    }
    if gen_ == 0 {
      Option::from(IndexFileNames::segment_file_name(base, "", ext))
    } else {
      // Format into a stack buffer large enough for the digits and an optional sign.
      let mut digits = [0; 14];
      let gen_str = base36(gen_, &mut digits);
      // The base-36 generation length is known. Reserve two more bytes for the underscore and
      // optional dot.
      let mut res = String::with_capacity(base.len() + gen_str.len() + ext.len() + 2);
      res.push_str(base);
      res.push('_');
      res.push_str(gen_str);

      if !ext.is_empty() {
        res.push('.');
        res.push_str(ext);
      }
      Option::from(res)
    }
  }
  /// Builds `<segment_name>_<segment_suffix>.<ext>`. An empty suffix omits the
  /// underscore, and an empty extension omits the dot. Supply `ext` without a
  /// leading dot. Use this naming convention for custom files so that compound
  /// file handling can identify the segment correctly.
  pub fn segment_file_name(segment_name: &str, segment_suffix: &str, ext: &str) -> String {
    if !ext.is_empty() || !segment_suffix.is_empty() {
      debug_assert!(!ext.starts_with('.'), "Extension should not start with '.'");
      let mut sb = String::with_capacity(segment_name.len() + 2 + segment_suffix.len() + ext.len());
      sb.push_str(segment_name);
      if !segment_suffix.is_empty() {
        sb.push('_');
        sb.push_str(segment_suffix);
      }
      if !ext.is_empty() {
        sb.push('.');
        sb.push_str(ext);
      }
      sb
    } else {
      segment_name.to_string()
    }
  }

  /// Calls `use_name` with the same name as [`Self::segment_file_name`]. An empty
  /// suffix and extension allow the callback to borrow the input directly.
  /// Otherwise the assembled UTF-8 name lives only for the callback.
  pub(crate) fn with_segment_file_name<R>(
    segment_name: &str,
    suffix: &str,
    ext: &str,
    use_name: impl FnOnce(&str) -> R,
  ) -> R {
    if suffix.is_empty() && ext.is_empty() {
      return use_name(segment_name);
    }
    debug_assert!(!ext.starts_with('.'), "Extension should not start with '.'");
    let mut name = smallvec::SmallVec::<u8, 64>::with_capacity(
      segment_name.len()
        + suffix.len()
        + ext.len()
        + usize::from(!suffix.is_empty())
        + usize::from(!ext.is_empty()),
    );
    name.extend_from_slice_copy(segment_name.as_bytes());
    if !suffix.is_empty() {
      name.push(b'_');
      name.extend_from_slice_copy(suffix.as_bytes());
    }
    if !ext.is_empty() {
      name.push(b'.');
      name.extend_from_slice_copy(ext.as_bytes());
    }
    let name = expect_invariant!(
      std::str::from_utf8(&name),
      "filename parts and separators are UTF-8"
    );
    use_name(name)
  }

  /// Tests for a literal dot followed by `ext` at the end of the name.
  /// Supply the extension without its leading dot.
  pub fn matches_extension(filename: &str, ext: &str) -> bool {
    filename
      .strip_suffix(ext)
      .is_some_and(|prefix| prefix.ends_with('.'))
  }
  /// Returns the byte index of the first underscore after byte zero, or the
  /// first dot if there is no such underscore. Returns `None` if neither exists.
  pub fn index_of_segment_name(filename: &str) -> Option<usize> {
    debug_assert!(filename.len() <= i32::MAX as usize);
    // ASCII '_' cannot occur inside a multi-byte UTF-8 character.
    if let Some(idx) = filename
      .as_bytes()
      .iter()
      .skip(1)
      .position(|&byte| byte == b'_')
    {
      Some(idx + 1)
    } else {
      // With no second underscore, the extension marks the end of the segment name.
      filename.find('.')
    }
  }

  /// Returns the suffix starting at [`Self::index_of_segment_name`], including
  /// the separating underscore or dot. Without a boundary the entire input is returned.
  pub fn strip_segment_name(filename: &str) -> &str {
    if let Some(idx) = IndexFileNames::index_of_segment_name(filename) {
      &filename[idx..]
    } else {
      filename
    }
  }

  /// Parses the base-36 generation of a codec file beginning with `_`. Returns
  /// zero when the file name has no generation component. A malformed number
  /// in a generation slot causes a parse error.
  pub fn parse_generation(filename: &str) -> Result<i64> {
    debug_assert!(filename.starts_with('_'), "Filename must start with '_'");

    let stripped = IndexFileNames::strip_extension(filename);
    let mut parts = stripped[1..].split('_');
    parts.next();
    let generation = parts.next();
    let remaining = parts.count();
    // After the leading underscore, recognize segment_gen and
    // segment_gen_codec_suffix. The other standard shapes, segment and
    // segment_codec_suffix, carry no generation.
    if (remaining == 0 || remaining == 2)
      && let Some(generation) = generation
    {
      // Generation digits use the same radix as file_name_from_generation.
      Ok(i64::from_str_radix(generation, 36)?)
    } else {
      Ok(0)
    }
  }
  /// Borrows the part before [`Self::index_of_segment_name`]. Without a
  /// boundary the entire input is the segment name.
  pub fn parse_segment_name(filename: &str) -> &str {
    if let Some(idx) = IndexFileNames::index_of_segment_name(filename) {
      &filename[..idx]
    } else {
      filename
    }
  }
  /// Returns the part before the first dot, or the whole name if there is no dot.
  pub fn strip_extension(filename: &str) -> &str {
    if let Some(idx) = filename.find('.') {
      &filename[..idx]
    } else {
      filename
    }
  }

  /// Returns everything after the first dot, including any further dots. A
  /// trailing first dot gives an empty extension. No dot gives `None`.
  pub fn get_extension(filename: &str) -> Option<&str> {
    if let Some(idx) = filename.find('.') {
      Some(&filename[idx + 1..])
    } else {
      None
    }
  }
}

use regex::Regex;
use std::sync::LazyLock;

/// Pattern that codec file names must match when registered with segment metadata.
pub static CODEC_FILE_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
  expect_invariant!(
    Regex::new(r"_[a-z0-9]+(_.*)?\..*"),
    "codec file pattern is a fixed valid regular expression",
  )
});
