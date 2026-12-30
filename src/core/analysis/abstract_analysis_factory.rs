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
use crate::core::util::version::{LATEST, Version};
use std::collections::HashMap;

/// Common argument handling for analysis factories.
#[derive(Debug)]
pub struct AbstractAnalysisFactory {
  original_args: HashMap<String, String>,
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

  /// Removes a decimal integer parameter or returns its default.
  pub fn get_int(
    args: &mut HashMap<String, String>,
    name: &str,
    default_value: i32,
  ) -> Result<i32> {
    let Some(value) = args.remove(name) else {
      return Ok(default_value);
    };
    let parsed = if value.is_ascii() {
      value.parse()
    } else {
      // Integer.parseInt uses Character.digit(char, 10) on individual UTF-16 units.
      // Each non-ASCII decimal range in the BMP starts with one of these zeroes.
      const ZEROES: &[u32] = &[
        0x0660, 0x06f0, 0x07c0, 0x0966, 0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66, 0x0ce6,
        0x0d66, 0x0de6, 0x0e50, 0x0ed0, 0x0f20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0,
        0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0,
        0xaa50, 0xabf0, 0xff10,
      ];
      value
        .chars()
        .map(|c| {
          let cp = c as u32;
          let i = ZEROES.partition_point(|&zero| zero <= cp);
          if i > 0 && cp - ZEROES[i - 1] < 10 {
            char::from(b'0' + (cp - ZEROES[i - 1]) as u8)
          } else {
            c
          }
        })
        .collect::<String>()
        .parse()
    };
    parsed.map_err(|_| LuceneError::number_format(format!("For input string: \"{value}\"")))
  }
}
