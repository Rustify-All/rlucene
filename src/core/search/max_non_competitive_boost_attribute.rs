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
use crate::core::index::BytesRef;
use crate::core::util::attribute::Attribute;

/// Publishes the weakest boost and its tie-breaking term during top-terms rewriting.
/// The rewrite keeps a queue across leaves and updates the active terms enumerator’s
/// attributes when the queue is full. [`FuzzyQuery`](crate::core::search::fuzzy_query::FuzzyQuery)
/// can use this cutoff to narrow the edit distance for subsequent candidates.
///
/// This API is for internal use.
pub trait MaxNonCompetitiveBoostAttribute: Attribute {
  /// Sets the boost cutoff. At equal boost, term order can still decide which term wins.
  fn set_max_non_competitive_boost(&mut self, max_non_competitive_boost: f32);

  /// Returns the boost cutoff. The default, negative infinity, admits every finite boost.
  fn get_max_non_competitive_boost(&self) -> f32;

  /// Sets the term used to break ties at the cutoff, or clears it with `None`.
  fn set_competitive_term(&mut self, competitive_term: Option<BytesRef<Vec<u8>>>);

  /// Borrows the term at the cutoff, if supplied. The default is `None`.
  fn get_competitive_term(&self) -> Option<&BytesRef<Vec<u8>>>;
}
