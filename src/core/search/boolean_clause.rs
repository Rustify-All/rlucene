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
use crate::core::search::query::{IntoQuery, Query};

/// A clause in a BooleanQuery.
#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub struct BooleanClause {
  pub query: Query,
  pub occur: Occur,
}
// Use a default query with optional occurrence for padding.
impl Default for BooleanClause {
  fn default() -> Self {
    Self {
      query: Query::default(),
      occur: Occur::Should,
    }
  }
}

impl BooleanClause {
  /// Constructs a BooleanClause.
  ///
  /// Accepts a concrete query or a `Query` value through `IntoQuery`.
  pub fn new<Q>(query: Q, occur: Occur) -> Self
  where
    Q: IntoQuery,
  {
    Self {
      query: query.into_query(),
      occur,
    }
  }

  pub fn is_prohibited(&self) -> bool {
    self.occur == Occur::MustNot
  }

  pub fn is_required(&self) -> bool {
    matches!(self.occur, Occur::Must | Occur::Filter)
  }

  pub fn is_scoring(&self) -> bool {
    matches!(self.occur, Occur::Must | Occur::Should)
  }
  pub fn occur(&self) -> &Occur {
    &self.occur
  }
  pub fn take_query(self) -> Query {
    self.query
  }
}

/// Specifies how clauses are to occur in matching documents.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Occur {
  /// Use this operator for clauses that *must* appear in the matching documents.
  Must,

  /// Like [`Occur::Must`] except that these clauses do not participate in scoring.
  Filter,

  /// A scoring clause that can match in addition to the required clauses. If there are no
  /// [`Self::Must`] or [`Self::Filter`] clauses, at least one [`Self::Should`] clause must
  /// match. A configured minimum can require more optional matches in either case.
  ///
  /// See [`Builder::set_minimum_number_should_match`](crate::core::search::boolean_query::Builder::set_minimum_number_should_match).
  Should,

  /// Excludes matching documents without contributing to the score. A Boolean query
  /// containing only prohibited clauses matches no documents.
  MustNot,
}

impl core::fmt::Display for Occur {
  fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
    match self {
      Occur::Must => write!(f, "+"),
      Occur::Filter => write!(f, "#"),
      Occur::Should => write!(f, ""),
      Occur::MustNot => write!(f, "-"),
    }
  }
}

impl Occur {
  pub fn is_required(self) -> bool {
    matches!(self, Occur::Must | Occur::Filter)
  }
  pub fn is_scoring(self) -> bool {
    matches!(self, Occur::Must | Occur::Should)
  }
  pub fn is_prohibited(self) -> bool {
    matches!(self, Occur::MustNot)
  }
  #[cfg(test)]
  pub const fn values() -> &'static [Occur] {
    &[Occur::Must, Occur::Filter, Occur::Should, Occur::MustNot]
  }
}
