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
use super::char_array_set::CharArraySet;
use super::character::Character;
use super::pattern::Pattern;
use super::wordlist_loader::WordlistLoader;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::version::{LATEST, Version};
use std::collections::{HashMap, HashSet};

/// Shared argument handling for tokenizer, token filter and character filter factories. The
/// helpers consume common settings and let each factory extract its own options.
#[derive(Debug)]
pub struct AbstractAnalysisFactory {
  // Unmodified configuration, including any common factory options.
  original_args: HashMap<String, String>,
  // Compatibility version, defaulting to the latest supported version.
  lucene_match_version: Version,
}

impl AbstractAnalysisFactory {
  /// Configuration key for the Lucene compatibility version.
  pub const LUCENE_MATCH_VERSION_PARAM: &'static str = "luceneMatchVersion";

  /// Error returned by the argument-free service loader constructor.
  pub fn default_ctor_exception() -> LuceneError {
    LuceneError::unsupported_operation(concat!(
      "Analysis factories cannot be instantiated without arguments. ",
      "Use applicable factory methods of TokenizerFactory, CharFilterFactory, or TokenFilterFactory."
    ))
  }

  /// Saves the original arguments, then consumes common factory options.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let original_args = args.clone();
    let version = args.remove(Self::LUCENE_MATCH_VERSION_PARAM);
    let lucene_match_version = if let Some(version) = version {
      Version::parse_leniently(&version)
        .map_err(|error| LuceneError::illegal_argument(error.to_string()))?
    } else {
      LATEST.clone()
    };
    // Consume the implementation and service names used by serialized configurations.
    args.remove("class");
    args.remove("name");
    Ok(Self {
      original_args,
      lucene_match_version,
    })
  }

  /// Returns the original configuration before options were consumed.
  pub fn get_original_args(&self) -> &HashMap<String, String> {
    &self.original_args
  }

  /// Returns the configured Lucene compatibility version.
  pub fn get_lucene_match_version(&self) -> &Version {
    &self.lucene_match_version
  }

  /// Removes a required configuration parameter.
  pub fn require(args: &mut HashMap<String, String>, name: &str) -> Result<String> {
    args.remove(name).ok_or_else(|| {
      LuceneError::illegal_argument(format!("Configuration Error: missing parameter '{name}'"))
    })
  }

  /// Removes a choice parameter and checks it against the allowed names.
  pub fn get(
    args: &mut HashMap<String, String>,
    name: &str,
    allowed_values: &[&str],
    default_value: &str,
  ) -> Result<String> {
    let Some(value) = args.remove(name) else {
      return Ok(default_value.to_owned());
    };
    if allowed_values.contains(&value.as_str()) {
      return Ok(value);
    }
    Err(LuceneError::illegal_argument(format!(
      "Configuration Error: '{name}' value must be one of [{}]",
      allowed_values.join(", ")
    )))
  }

  /// Removes a required decimal integer parameter.
  pub fn require_int(args: &mut HashMap<String, String>, name: &str) -> Result<i32> {
    Self::parse_int(&Self::require(args, name)?)
  }

  /// Removes a decimal integer parameter or returns its default.
  pub fn get_int(
    args: &mut HashMap<String, String>,
    name: &str,
    default_value: i32,
  ) -> Result<i32> {
    let Some(value) = args.remove(name) else {
      return Ok(default_value);
    };
    Self::parse_int(&value)
  }

  pub(crate) fn parse_int(value: &str) -> Result<i32> {
    let parsed = if value.is_ascii() {
      value.parse()
    } else {
      // Integer.parseInt uses Character.digit(char, 10) on individual UTF-16 units.
      value
        .chars()
        .map(|c| {
          if !c.is_ascii() && c.len_utf16() == 1 && Character::is_digit(c) {
            char::from(b'0' + Character::get_numeric_value(c))
          } else {
            c
          }
        })
        .collect::<String>()
        .parse()
    };
    parsed.map_err(|_| LuceneError::number_format(format!("For input string: \"{value}\"")))
  }

  /// Consumes a boolean option. Only the string "true", ignoring case, is true.
  pub fn get_boolean(args: &mut HashMap<String, String>, name: &str, default_value: bool) -> bool {
    args
      .remove(name)
      .map_or(default_value, |s| s.eq_ignore_ascii_case("true"))
  }

  /// Removes a required floating-point value and parses it as `f32`. A missing key or an invalid
  /// value returns an error.
  pub fn require_float(args: &mut HashMap<String, String>, name: &str) -> Result<f32> {
    Self::parse_float(&Self::require(args, name)?)
  }

  /// Removes and parses an optional `f32` value. Only a missing key selects `default_value`. A
  /// malformed value still returns an error.
  pub fn get_float(
    args: &mut HashMap<String, String>,
    name: &str,
    default_value: f32,
  ) -> Result<f32> {
    let Some(value) = args.remove(name) else {
      return Ok(default_value);
    };
    Self::parse_float(&value)
  }

  // Trim the same leading and trailing characters as String.trim, including control characters
  // through U+0020. Model components and token suffixes use this parser too.
  pub(crate) fn parse_float(value: &str) -> Result<f32> {
    let text = value.trim_matches(|ch| ch <= ' ');
    if text.is_empty() {
      return Err(LuceneError::number_format("empty String"));
    }
    crate::core::util::number::parse_java_float(text)
      .ok_or_else(|| LuceneError::number_format(format!("For input string: \"{text}\"")))
  }

  /// Reads comma and whitespace separated values. Empty lists give no set.
  pub fn get_set(args: &mut HashMap<String, String>, name: &str) -> Option<HashSet<String>> {
    let value = args.remove(name)?;
    let set: HashSet<_> = value
      .split([',', ' ', '\t', '\n', '\r', '\u{b}', '\u{c}'])
      .filter(|item| !item.is_empty())
      .map(str::to_owned)
      .collect();
    (!set.is_empty()).then_some(set)
  }

  /// Consumes a single Java char. Supplementary code points occupy two UTF-16 units.
  pub fn get_char(
    args: &mut HashMap<String, String>,
    name: &str,
    default_value: char,
  ) -> Result<char> {
    let Some(value) = args.remove(name) else {
      return Ok(default_value);
    };
    let mut chars = value.chars();
    if let Some(c) = chars.next()
      && c.len_utf16() == 1
      && chars.next().is_none()
    {
      return Ok(c);
    }
    Err(LuceneError::illegal_argument(format!(
      "{name} should be a char. \"{value}\" is invalid"
    )))
  }

  /// Compile the required pattern and identify the factory in configuration errors.
  pub fn get_pattern<F>(args: &mut HashMap<String, String>, name: &str) -> Result<Pattern> {
    let expression = Self::require(args, name)?;
    Pattern::compile(&expression).map_err(|err| {
      let factory = std::any::type_name::<F>()
        .rsplit("::")
        .next()
        .unwrap_or_default();
      LuceneError::illegal_argument(format!(
        "Configuration Error: '{name}' can not be parsed in {factory}: {err}"
      ))
    })
  }

  /// Merges UTF-8 word lists from comma-separated resource names into a set with the requested
  /// case sensitivity. Skips blank lines and `#` comments. Returns `None` for an empty file list.
  pub fn get_word_set<L: ResourceLoader + ?Sized>(
    loader: &L,
    word_files: &str,
    ignore_case: bool,
  ) -> Result<Option<CharArraySet>> {
    let files = Self::split_file_names(word_files);
    if files.is_empty() {
      return Ok(None);
    }
    let mut words = CharArraySet::new(ignore_case);
    for file in files {
      let lines = Self::get_lines(loader, file.trim_matches(|c| c <= ' '))?;
      words.add_all(lines);
    }
    Ok(Some(words))
  }

  /// Reads the non-comment lines of a single resource.
  pub fn get_lines<L: ResourceLoader + ?Sized>(loader: &L, resource: &str) -> Result<Vec<String>> {
    WordlistLoader::get_lines(loader.open_resource(resource)?)
  }

  /// Loads a comma-separated list of Snowball resources into one set with the requested case
  /// sensitivity. A vertical bar introduces a comment. Returns `None` for an empty file list.
  pub fn get_snowball_word_set<L: ResourceLoader + ?Sized>(
    loader: &L,
    word_files: &str,
    ignore_case: bool,
  ) -> Result<Option<CharArraySet>> {
    let files = Self::split_file_names(word_files);
    if files.is_empty() {
      return Ok(None);
    }
    let mut words = CharArraySet::new(ignore_case);
    for file in files {
      let stream = loader.open_resource(file.trim_matches(|c| c <= ' '))?;
      WordlistLoader::get_snowball_word_set(stream, &mut words)?;
    }
    Ok(Some(words))
  }

  /// Splits file names at unescaped commas. Use `\,` for a comma in a file name.
  pub fn split_file_names(file_names: &str) -> Vec<String> {
    Self::split_at(',', file_names)
  }

  /// Preserves whitespace and removes a backslash immediately before the separator.
  pub fn split_at(separator: char, list: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut item = String::new();
    for ch in list.chars() {
      if ch == separator {
        if item.ends_with('\\') {
          item.pop();
        } else {
          result.push(std::mem::take(&mut item));
          continue;
        }
      }
      item.push(ch);
    }
    if !item.is_empty() || list.is_empty() {
      result.push(item);
    } else {
      // String.split discards trailing empty items.
      while result.last().is_some_and(String::is_empty) {
        result.pop();
      }
    }
    result
  }

  /// Rejects any parameters left after the factory has consumed its supported options.
  pub(crate) fn reject_unknown(args: &HashMap<String, String>) -> Result<()> {
    if !args.is_empty() {
      let unknown = args
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ");
      return Err(LuceneError::illegal_argument(format!(
        "Unknown parameters: {{{unknown}}}"
      )));
    }
    Ok(())
  }
}
