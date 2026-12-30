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
use strum::EnumCount;
use strum_macros::{Display, EnumCount, FromRepr};

// Keep variants ordered by increasing indexing detail. Callers compare options using the
// derived ordering.
/// Experimental choice of the information to store in postings.
#[derive(
  Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd, FromRepr, Hash, EnumCount, Display,
)]
#[repr(u8)]
pub enum IndexOptions {
  /// No postings are indexed for this field.
  None,
  /// Stores only document IDs. Scoring treats the term frequency as one per
  /// matching document. Queries that need positions, such as a multi-term
  /// phrase query, cannot run on these postings.
  Docs,
  /// Stores document IDs and frequencies for scoring. Queries that require
  /// positions cannot run on these postings.
  DocsAndFreqs,
  /// Stores document IDs, frequencies and positions. This is the usual choice
  /// for full-text fields supporting scoring and phrase queries.
  DocsAndFreqsAndPositions,
  /// Also stores the start and end offsets supplied during inversion alongside
  /// each position. The offset units depend on the token source.
  DocsAndFreqsAndPositionsAndOffsets,
}
impl IndexOptions {
  pub fn values() -> impl Iterator<Item = Self> {
    (0..Self::COUNT).filter_map(|v| Self::from_repr(v as u8))
  }
}
/// Use the unindexed variant for default and padding entries.
impl Default for IndexOptions {
  fn default() -> Self {
    IndexOptions::None
  }
}
