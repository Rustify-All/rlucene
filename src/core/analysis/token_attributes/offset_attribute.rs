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
use crate::core::util::attribute::Attribute;
use crate::core::util::error::lucene_error::Result;

/// The half-open range of the token in the source text. Lucene's text
/// tokenizers report offsets in UTF-16 code units, corrected for character
/// filters. A supplementary character contributes two units but occupies
/// a single slot in a Rust character term buffer.
pub trait OffsetAttribute: Attribute {
  #[cfg(any(test, debug_assertions))]
  const ATTRIBUTE_NAME: &'static str = NAME;

  /// Returns the token's inclusive start in the source. The difference
  /// between [`Self::end_offset`] and this value can differ from the term
  /// length, for example after stemming or when a character takes two
  /// UTF-16 units. See [`Self::set_offset`].
  fn start_offset(&self) -> i32;

  /// Sets the starting and ending offset.
  ///
  /// # Errors
  ///
  /// Implementations should return errors if `start_offset` or `end_offset`
  /// are negative, or if `start_offset > end_offset`.
  ///
  /// See also: [`Self::start_offset`], [`Self::end_offset`]
  fn set_offset(&mut self, start_offset: i32, end_offset: i32) -> Result<()>;

  /// Returns the token's exclusive end in the source. Subtract
  /// [`Self::start_offset`] to obtain its original span in the same
  /// offset units. See [`Self::set_offset`].
  fn end_offset(&self) -> i32;
}

pub const NAME: &str = "OffsetAttribute";
