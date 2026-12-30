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
use icu_casemap::CaseMapper;
use icu_properties::{GeneralCategoryGroup, maps};

const CASE_MAPPER: CaseMapper = CaseMapper::new();

/// Java Character properties used by letter tokenization and simple case conversion.
pub(crate) struct Character;

impl Character {
  /// Tests the five Unicode letter categories Lu, Ll, Lt, Lm and Lo.
  #[inline]
  pub(crate) fn is_letter(ch: char) -> bool {
    if ch.is_ascii() {
      return ch.is_ascii_alphabetic();
    }
    GeneralCategoryGroup::Letter.contains(maps::general_category().get(ch))
  }

  #[inline]
  pub(super) fn to_lower_case(ch: char) -> char {
    if ch < '\u{C0}' {
      return ch.to_ascii_lowercase();
    }
    CASE_MAPPER.simple_lowercase(ch)
  }

  #[inline]
  pub(super) fn to_upper_case(ch: char) -> char {
    if ch.is_ascii() {
      return ch.to_ascii_uppercase();
    }
    CASE_MAPPER.simple_uppercase(ch)
  }
}
