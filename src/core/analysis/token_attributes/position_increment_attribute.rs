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

/// Determines the position of this token relative to the previous token in a [`TokenStream`](crate::core::analysis::token_stream::TokenStream),
/// used in phrase searching.
///
/// The default value is `1`. At the start of a field, indexing requires
/// a positive first increment. A later increment of zero is valid.
///
/// Common uses include the following.
///
/// - Set the increment to zero to put multiple terms in the same position.
///   For example, give the first stem of a word an increment of one and all
///   other stems an increment of zero. A phrase containing any of the stems
///   can match. Repeating a token at the same position can also boost its score.
/// - Use increments greater than one to inhibit exact phrase matches. A stop
///   filter can add the position increments of removed stop words to that of
///   the next retained word. Exact phrases requiring adjacent terms then match
///   only when there are no intervening stop words.
///
/// # See
/// [`PostingsEnum`](crate::core::index::postings_enum::PostingsEnum)
pub trait PositionIncrementAttribute: Attribute {
  #[cfg(any(test, debug_assertions))]
  const ATTRIBUTE_NAME: &'static str = NAME;

  /// Set the position increment. The default value is `1`.
  ///
  /// # Parameters
  ///
  /// - `position_increment` is the nonnegative distance from the prior term.
  ///
  /// # Error
  ///
  /// Error if `position_increment < 0`.
  ///
  /// See [`Self::get_position_increment`].
  fn set_position_increment(&mut self, position_increment: i32) -> Result<()>;

  /// Returns the position increment of the current token.
  ///
  /// # See
  ///
  /// [`set_position_increment`](PositionIncrementAttribute::set_position_increment)
  fn get_position_increment(&self) -> i32;
}

pub const NAME: &str = "PositionIncrementAttribute";
