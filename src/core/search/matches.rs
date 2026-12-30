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
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::util::error::lucene_error::Result;

/// Describes a single document’s matches. Call [`Self::get_matches`] for a field’s
/// positions and optional offsets. Repeated requests can return fresh iterators.
/// Implementations may use interior mutability, so concurrent access requires
/// an implementation that supports sharing.
pub trait Matches {
  type Iterator<'a>: MatchesIterator
  where
    Self: 'a;
  type SubMatches: Matches;
  /// Returns a [`MatchesIterator`] over the
  /// matches for a single field,
  /// or `None` if there are no matches in that field.
  fn get_matches(&self, field: &str) -> Result<Option<Self::Iterator<'_>>>;

  /// Returns a collection of [`Matches`] that make up this instance;
  /// if it is not a composite, then this returns an empty list.
  fn get_sub_matches(&self) -> &[Self::SubMatches];

  fn field(&self) -> &[String];
}

impl<T> Matches for Box<T>
where
  T: Matches + ?Sized,
{
  type Iterator<'a>
    = T::Iterator<'a>
  where
    Self: 'a;
  type SubMatches = T::SubMatches;
  fn get_matches(&self, field: &str) -> Result<Option<Self::Iterator<'_>>> {
    (**self).get_matches(field)
  }

  fn get_sub_matches(&self) -> &[Self::SubMatches] {
    (**self).get_sub_matches()
  }

  fn field(&self) -> &[String] {
    (**self).field()
  }
}
