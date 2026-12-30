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
/// Specifies whether a search needs scores and whether it must visit every match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd)]
pub enum ScoreMode {
  /// Visits every match and makes its score available.
  Complete,

  /// Visits every match without requiring scores.
  CompleteNoScores,

  /// Requests scores and permits skipping noncompetitive hits using
  /// [`Scorable::set_min_competitive_score`](crate::core::search::scorable::Scorable::set_min_competitive_score).
  TopScores,

  /// Collects top field-sorted hits without scores. A collector can supply an
  /// iterator to skip documents that cannot compete.
  TopDocs,

  /// Collects top field-sorted hits with scores, for example when score is a
  /// secondary key. The collector can still supply a competitive iterator.
  TopDocsWithScores,
}

impl ScoreMode {
  /// Whether this [`ScoreMode`] needs to compute scores.
  pub fn needs_scores(&self) -> bool {
    match self {
      ScoreMode::Complete => true,
      ScoreMode::CompleteNoScores => false,
      ScoreMode::TopScores => true,
      ScoreMode::TopDocs => false,
      ScoreMode::TopDocsWithScores => true,
    }
  }

  /// Returns `true` if every matching document must be visited. The top-hit modes
  /// permit skipping noncompetitive matches.
  pub fn is_exhaustive(&self) -> bool {
    match self {
      ScoreMode::Complete => true,
      ScoreMode::CompleteNoScores => true,
      ScoreMode::TopScores => false,
      ScoreMode::TopDocs => false,
      ScoreMode::TopDocsWithScores => false,
    }
  }
  #[cfg(test)]
  pub const fn values() -> &'static [ScoreMode] {
    &[
      ScoreMode::Complete,
      ScoreMode::CompleteNoScores,
      ScoreMode::TopScores,
      ScoreMode::TopDocs,
      ScoreMode::TopDocsWithScores,
    ]
  }
}
