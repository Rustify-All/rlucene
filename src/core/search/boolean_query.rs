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
use crate::core::search::similarities_impl::similarities::Similarity;
use std::fmt::Write as _;

use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::term_states::build;
use crate::core::search::boolean_clause::{BooleanClause, Occur};
use crate::core::search::boolean_weight::{BooleanWeight, WeightedBooleanClause};
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::index_searcher::{IndexSearcher, get_max_clause_count};
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::query::{IntoQuery, Query, QueryBase};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::term_query::TermQuery;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use smallvec::SmallVec;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// A query that matches documents matching boolean combinations of other queries, e.g.
/// [`TermQuery`]s, [`PhraseQuery`](crate::core::search::phrase_query::PhraseQuery)s or other [`BooleanQuery`]s.
#[derive(Debug, Clone)]
pub struct BooleanQuery {
  id: Identity,
  minimum_number_should_match: i32,
  // Preserve caller order for display and iteration.
  pub(crate) clauses: Vec<BooleanClause>,
  // Keep the per-occurrence indices private. Equality and hashing must count repeated SHOULD and
  // MUST clauses but ignore duplicate FILTER and MUST_NOT clauses.
  clause_sets: [SmallVec<usize, 4>; 4],
}

impl BooleanQuery {
  fn new(minimum_number_should_match: i32, clauses: Vec<BooleanClause>) -> BooleanQuery {
    let mut clause_sets: [SmallVec<usize, 4>; 4] = std::array::from_fn(|_| SmallVec::new());
    for occur in [Occur::Should, Occur::Must] {
      let count = clauses
        .iter()
        .filter(|clause| clause.occur == occur)
        .count();
      clause_sets[occur as usize].reserve_exact(count);
    }

    for (idx, clause) in clauses.iter().enumerate() {
      let occur = clause.occur;

      match occur {
        Occur::Should | Occur::Must => {
          clause_sets[occur as usize].push(idx);
        },

        Occur::Filter | Occur::MustNot => {
          let indices = &mut clause_sets[occur as usize];

          let exists = indices.iter().any(|&i| clauses[i].query == clause.query);
          if !exists {
            indices.push(idx);
          }
        },
      }
    }

    BooleanQuery {
      id: Identity::new(),
      minimum_number_should_match,
      clauses,
      clause_sets,
    }
  }

  /// Gets the minimum number of the optional [`BooleanClause`]s which must be satisfied.
  pub fn get_minimum_number_should_match(&self) -> i32 {
    self.minimum_number_should_match
  }

  /// Borrows all clauses in their original order. Iterate with
  /// `for clause in query.clauses() { /* ... */ }`.
  pub fn clauses(&self) -> &[BooleanClause] {
    &self.clauses
  }

  /// Returns indices into [`Self::clauses`] for the given [`Occur`].
  /// Equal filters and prohibited clauses share a single index.
  pub fn get_clauses_idx(&self, occur: Occur) -> &[usize] {
    &self.clause_sets[occur as usize]
  }
  /// Returns whether every clause is optional and the configured minimum is at most one.
  pub(crate) fn is_pure_disjunction(&self) -> bool {
    self.clauses.len() == self.get_clauses_idx(Occur::Should).len()
      && self.minimum_number_should_match <= 1
  }

  /// Checks for a pure disjunction of exactly two term queries.
  pub(crate) fn is_two_clause_pure_disjunction_with_terms(&self) -> bool {
    self.clauses.len() == 2
      && self.is_pure_disjunction()
      && matches!(self.clauses[0].query, Query::Term(_))
      && matches!(self.clauses[1].query, Query::Term(_))
  }
  pub fn rewrite_no_scoring(&self) -> Result<Option<Query>> {
    // Leave original clauses borrowed until a replacement is needed.
    let mut changes = Vec::new();
    let mut kept = 0;
    let keep_should = self.get_minimum_number_should_match() > 0
      || (self.get_clauses_idx(Occur::Must).len() + self.get_clauses_idx(Occur::Filter).len() == 0);

    for (index, clause) in self.clauses().iter().enumerate() {
      let query = &clause.query;
      // Strip scoring wrappers and recurse only through rewrite_no_scoring. Calling the
      // full rewrite as well at each level could double the work per level, making the
      // cost exponential in query depth.
      let mut rewritten = query;
      if let Query::Boost(boost_query) = rewritten {
        rewritten = boost_query.get_query();
      }
      if let Query::ConstantScore(constant_score_query) = rewritten {
        rewritten = constant_score_query.get_query();
      }
      let nested = if let Query::Boolean(boolean_query) = rewritten {
        boolean_query.rewrite_no_scoring()?
      } else {
        None
      };
      let occur = clause.occur;
      if occur == Occur::Should && !keep_should {
        // A required clause already supplies the candidate set and no optional match is
        // required, so this clause can only affect scoring.
        changes.push((index, None));
        continue;
      }
      if kept >= get_max_clause_count() {
        return Err(LuceneError::too_many_clauses(""));
      }
      kept += 1;

      let replacement = nested.as_ref().unwrap_or(rewritten);
      if occur == Occur::Must
        || (!std::ptr::eq(query, replacement) && query.identity() != replacement.identity())
      {
        // Without scores a required clause only needs to filter documents.
        let occur = if occur == Occur::Must {
          Occur::Filter
        } else {
          occur
        };
        let query = match nested {
          Some(nested) => Cow::Owned(nested),
          None => Cow::Borrowed(rewritten),
        };
        changes.push((index, Some((query, occur))));
      }
    }

    if changes.is_empty() {
      return Ok(None);
    }

    let mut clauses = Vec::with_capacity(kept);
    let mut first = 0;
    for (index, replacement) in changes {
      clauses.extend(self.clauses()[first..index].iter().cloned());
      if let Some((query, occur)) = replacement {
        clauses.push(BooleanClause::new(query.into_owned(), occur));
      }
      first = index + 1;
    }
    clauses.extend(self.clauses()[first..].iter().cloned());
    Ok(Some(
      BooleanQuery::new(self.minimum_number_should_match, clauses).into(),
    ))
  }
  #[cfg_attr(test, allow(clippy::mutable_key_type))]
  fn as_counts_map(&self) -> HashMap<(Occur, &Query), usize> {
    let mut m = HashMap::new();
    for occur in [Occur::Must, Occur::Filter, Occur::Should, Occur::MustNot] {
      let indices = self.get_clauses_idx(occur);
      for &idx in indices {
        let q = &self.clauses[idx].query;
        *m.entry((occur, q)).or_insert(0) += 1;
      }
    }
    m
  }
  pub(crate) fn raw_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<BooleanWeight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    let mut weighted_clauses = Vec::with_capacity(self.clauses().len());
    for (clause_index, c) in self.clauses.iter().enumerate() {
      let clause_score_mode = if c.is_scoring() {
        score_mode
      } else {
        &ScoreMode::CompleteNoScores
      };
      let weight = searcher.create_weight(c.query.clone(), *clause_score_mode, boost)?;

      weighted_clauses.push(WeightedBooleanClause::new(clause_index, weight));
    }
    Ok(BooleanWeight::<_, SIM> {
      weighted_clauses: weighted_clauses.into_boxed_slice(),
      query: self,
      score_mode: *score_mode,
    })
  }
  /// Prepares the two term queries and their conjunction for inclusion–exclusion counting.
  /// The union count is the sum of the two counts minus the intersection count.
  pub(crate) fn rewrite_two_clause_disjunction_with_terms_for_count<IRC, SIM>(
    &mut self,
    index_searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<[Query; 3]>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
  {
    if self.clauses.len() != 2 {
      return Err(LuceneError::illegal_state(
        "two-clause count rewrite requires exactly two clauses",
      ));
    }

    let mut new_query = Builder::new();
    let mut queries: [Option<Query>; 2] = [None, None];

    for (clause, result) in self.clauses.iter_mut().zip(&mut queries) {
      let term_query = match &mut clause.query {
        Query::Term(q) => q,
        _ => {
          return Err(LuceneError::unsupported_operation("expected TermQuery"));
        },
      };

      if term_query.get_term_states().is_none() {
        let term_states = build(index_searcher, term_query.get_term(), false)?;
        // Keep the lazy term states on the original clause too, so a fallback to the
        // disjunction can reuse any leaf lookups completed while counting.
        *term_query =
          TermQuery::with_term_state(term_query.get_term(), Some(Arc::new(term_states)));
      }

      new_query.add(term_query.clone(), Occur::Must)?;
      *result = Some(term_query.clone().into());
    }

    let conjunction = new_query.build().into();
    match queries {
      [Some(first), Some(second)] => Ok([first, second, conjunction]),
      _ => Err(LuceneError::illegal_state(
        "two-clause count rewrite did not create three queries",
      )),
    }
  }
}

impl Hash for BooleanQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.minimum_number_should_match.hash(state);
    // Hash only the indexed occurrences. Summing the clause hashes makes order irrelevant
    // while retaining multiplicity for scoring clauses.
    let mut clause_count = 0;
    let mut clauses_hash = 0_u64;
    for occur in [Occur::Must, Occur::Filter, Occur::Should, Occur::MustNot] {
      let indices = self.get_clauses_idx(occur);
      clause_count += indices.len();
      for &idx in indices {
        let mut h = DefaultHasher::new();
        occur.hash(&mut h);
        self.clauses[idx].query.hash(&mut h);
        clauses_hash = clauses_hash.wrapping_add(h.finish());
      }
    }
    clause_count.hash(state);
    clauses_hash.hash(state);
  }
}

impl PartialEq for BooleanQuery {
  /// Equality requires identical minimum match counts and the same clauses
  /// for each occurrence, in any order. Duplicate `Should` and `Must` clauses
  /// count separately. Duplicates of `Filter` and `MustNot` clauses are ignored.
  #[cfg_attr(test, allow(clippy::mutable_key_type))]
  fn eq(&self, other: &Self) -> bool {
    if self.minimum_number_should_match != other.minimum_number_should_match
      || self
        .clause_sets
        .iter()
        .zip(&other.clause_sets)
        .any(|(left, right)| left.len() != right.len())
    {
      return false;
    }

    let mut remaining = self.as_counts_map();
    for occur in [Occur::Must, Occur::Filter, Occur::Should, Occur::MustNot] {
      for &idx in other.get_clauses_idx(occur) {
        let query = &other.clauses[idx].query;
        match remaining.get_mut(&(occur, query)) {
          Some(count) if *count != 0 => *count -= 1,
          _ => return false,
        }
      }
    }
    true
  }
}

impl Eq for BooleanQuery {}

impl HasIdentity for BooleanQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}
impl QueryBase for BooleanQuery {
  type Weight<IRC, SIM>
    = BooleanWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  /// Formats a human-readable Boolean query relative to `field`.
  fn to_string(&self, field: &str) -> Result<String> {
    let mut buffer = String::new();
    let need_parens = self.minimum_number_should_match > 0;

    if need_parens {
      buffer.push('(');
    }

    for (i, clause) in self.clauses.iter().enumerate() {
      write!(buffer, "{}", clause.occur)?;
      let is_boolean = matches!(&clause.query, Query::Boolean(_));
      // Parenthesize nested Boolean queries to preserve grouping.
      if is_boolean {
        buffer.push('(');
        buffer.push_str(&clause.query.to_string(field)?);
        buffer.push(')');
      } else {
        buffer.push_str(&clause.query.to_string(field)?);
      }

      if i != self.clauses.len() - 1 {
        buffer.push(' ');
      }
    }

    if need_parens {
      buffer.push(')');
    }

    if self.minimum_number_should_match > 0 {
      buffer.push('~');
      write!(buffer, "{}", self.minimum_number_should_match)?;
    }

    Ok(buffer)
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    let weight = self.raw_weight(searcher, score_mode, boost)?;
    Ok(weight)
  }
  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    if self.clauses.is_empty() {
      return Ok(Some(
        MatchNoDocsQuery::with_reason("empty BooleanQuery").into(),
      ));
    }
    // Prohibited clauses alone have no positive set of documents to restrict.
    let must_not_len = self.get_clauses_idx(Occur::MustNot).len();
    if self.clauses.len() == must_not_len {
      return Ok(Some(Query::MatchNoDocs(MatchNoDocsQuery::with_reason(
        "pure negative BooleanQuery",
      ))));
    }

    // Unwrap a single positive clause when the minimum permits it. Preserve the zero
    // score of a lone filter.
    if self.clauses.len() == 1 {
      let clause = &self.clauses[0];

      if self.minimum_number_should_match == 1 && clause.occur == Occur::Should {
        let v = self.clauses[0].clone();
        return Ok(Some(v.query));
      } else if self.minimum_number_should_match == 0 {
        match clause.occur {
          Occur::Should | Occur::Must => {
            let v = self.clauses[0].clone();
            return Ok(Some(v.query));
          },
          Occur::Filter => {
            // no scoring clauses, so return a score of 0
            {
              let v = self.clauses[0].clone();
              return Ok(Some(Query::Boost(BoostQuery::new(
                Query::ConstantScore(ConstantScoreQuery::new(v.query)),
                0.0,
              )?)));
            };
          },
          Occur::MustNot => return Err(LuceneError::illegal_state("should not be here")),
        }
      }
    }
    // Rewrite the children before applying the structural rules below.
    {
      // Record replacements and omissions by index. Rebuild only when a child changed.
      let mut changes = Vec::new();
      let mut actually_rewritten = false;
      let mut kept = 0;
      for (index, clause) in self.clauses().iter().enumerate() {
        let query = &clause.query;
        let occur = clause.occur;
        let rewritten = match occur {
          Occur::Filter | Occur::MustNot if !matches!(query, Query::Term(_)) => {
            // Apply the extra constant-score simplifications to nonscoring clauses other than
            // terms. Unwrap any remaining constant-score wrapper before storing the clause.
            let rewritten = ConstantScoreQuery::rewrite_inner(query, query.rewrite(searcher))?;
            match rewritten {
              Some(Query::ConstantScore(constant_score_query)) => {
                Some(constant_score_query.into_inner())
              },
              rewritten => rewritten,
            }
          },
          _ => query.rewrite(searcher)?,
        };
        let replacement = rewritten.as_ref().unwrap_or(query);
        if rewritten
          .as_ref()
          .is_some_and(|replacement| replacement.identity() != query.identity())
          || matches!(query, Query::MatchNoDocs(_))
        {
          actually_rewritten = true;
          if matches!(replacement, Query::MatchNoDocs(_)) {
            match occur {
              // A clause that never matches can neither contribute an optional hit nor exclude
              // one.
              Occur::Should | Occur::MustNot => {
                changes.push((index, None));
                continue;
              },
              Occur::Must | Occur::Filter => {
                return Ok(Some(rewritten.unwrap_or_else(|| query.clone())));
              },
            }
          }
        }
        // This is the same check as Builder::add_clause, at the same point in traversal.
        if kept >= get_max_clause_count() {
          return Err(LuceneError::too_many_clauses(""));
        }
        kept += 1;
        if rewritten.is_some() {
          changes.push((index, rewritten));
        }
      }
      if actually_rewritten {
        let mut clauses = Vec::with_capacity(kept);
        let mut first = 0;
        for (index, replacement) in changes {
          clauses.extend(self.clauses()[first..index].iter().cloned());
          if let Some(query) = replacement {
            clauses.push(BooleanClause::new(query, self.clauses()[index].occur));
          }
          first = index + 1;
        }
        clauses.extend(self.clauses()[first..].iter().cloned());
        return Ok(Some(
          BooleanQuery::new(self.minimum_number_should_match, clauses).into(),
        ));
      }
    }
    // Keep the later rules in a separate call frame: their owned Query temporaries must not
    // occupy the stack at every level while recursively rewriting children in debug builds.
    let rewrite_non_recursive = || -> Result<Option<Query>> {
      // remove duplicate FILTER and MUST_NOT clauses
      {
        let mut clause_count = 0;
        for queries in &self.clause_sets {
          clause_count += queries.len();
        }

        if clause_count != self.clauses.len() {
          // Only filters and exclusions are deduplicated in clause_sets. A smaller total
          // means we can rebuild the query with one copy of each.
          let mut rewritten = Builder::new();
          rewritten.set_minimum_number_should_match(self.minimum_number_should_match);

          for occur in [Occur::Must, Occur::Filter, Occur::Should, Occur::MustNot] {
            let indices = self.get_clauses_idx(occur);
            for &idx in indices {
              let clause = self.clauses[idx].clone();
              rewritten.add(clause.query, occur)?;
            }
          }

          return Ok(Some(rewritten.build().into()));
        }
      }

      // Check whether some clauses are both required and excluded
      let must_not = self.get_clauses_idx(Occur::MustNot);

      if !must_not.is_empty() {
        let must = self.get_clauses_idx(Occur::Must);
        let filter = self.get_clauses_idx(Occur::Filter);

        if must_not.iter().any(|&mn_idx| {
          let q = &self.clauses[mn_idx].query;
          must.iter().any(|&m_idx| self.clauses[m_idx].query == *q)
            || filter.iter().any(|&f_idx| self.clauses[f_idx].query == *q)
        }) {
          return Ok(Some(
            MatchNoDocsQuery::with_reason("FILTER or MUST clause also in MUST_NOT").into(),
          ));
        }

        if must_not
          .iter()
          .any(|&idx| matches!(self.clauses[idx].query, Query::MatchAllDocs(_)))
        {
          return Ok(Some(
            MatchNoDocsQuery::with_reason("MUST_NOT clause is MatchAllDocsQuery").into(),
          ));
        }
      }

      // Remove redundant filters while keeping a required positive clause.
      let filter_idx = self.get_clauses_idx(Occur::Filter);

      if !filter_idx.is_empty() {
        let must_indices = self.get_clauses_idx(Occur::Must);

        let mut new_filter_ixd = SmallVec::<usize, 8>::from(filter_idx);
        let mut modified = false;

        // A match-all filter is redundant only if another required clause remains. Without
        // it a purely optional disjunction could start requiring a match.
        if new_filter_ixd.len() > 1 || !must_indices.is_empty() {
          let before = new_filter_ixd.len();
          new_filter_ixd.retain(|&idx| !matches!(self.clauses[idx].query, Query::MatchAllDocs(_)));
          modified |= new_filter_ixd.len() != before;
        }

        let before = new_filter_ixd.len();
        new_filter_ixd.retain(|&f_idx| {
          let fq = &self.clauses[f_idx].query;
          !must_indices
            .iter()
            .any(|&m_idx| self.clauses[m_idx].query == *fq)
        });

        modified |= new_filter_ixd.len() != before;

        if modified {
          let mut builder = Builder::new();
          builder.set_minimum_number_should_match(self.get_minimum_number_should_match());

          for clause in &self.clauses {
            if clause.occur != Occur::Filter {
              builder.add_clause(clause.clone())?;
            }
          }

          for idx in new_filter_ixd {
            let v = self.clauses[idx].clone();
            debug_assert!(!matches!(v.query, Query::Dummy(_)));
            builder.add(v.query, Occur::Filter)?;
          }

          return Ok(Some(builder.build().into()));
        }
      }

      // A query used as both a filter and a scoring alternative must match and score.
      let should_indices = self.get_clauses_idx(Occur::Should);
      let filter_indices = self.get_clauses_idx(Occur::Filter);

      if !should_indices.is_empty() && !filter_indices.is_empty() {
        // Compare query values so separately constructed equal queries are recognized.
        let intersection: SmallVec<usize, 8> = filter_indices
          .iter()
          .cloned()
          .filter(|&f_idx| {
            let fq = &self.clauses[f_idx].query;
            should_indices
              .iter()
              .any(|&s_idx| self.clauses[s_idx].query == *fq)
          })
          .collect();

        if !intersection.is_empty() {
          let mut builder = Builder::new();
          let mut min_should_match = self.get_minimum_number_should_match();
          for clause in &self.clauses {
            let in_intersection = intersection
              .iter()
              .any(|&idx| self.clauses[idx].query == clause.query);

            // Promote each matching SHOULD occurrence, drop the redundant filter and reduce
            // the optional minimum once per promoted occurrence.
            // TODO: Avoid cloning the promoted query when rebuilding.
            if in_intersection {
              if clause.occur == Occur::Should {
                builder.add(clause.query.clone(), Occur::Must)?;
                min_should_match = min_should_match.wrapping_sub(1);
              }
            } else {
              builder.add_clause(clause.clone())?;
            }
          }

          builder.set_minimum_number_should_match(min_should_match.max(0));
          return Ok(Some(builder.build().into()));
        }
      }

      // When at most one optional match is required, multiply nested boosts and sum the
      // products for equal SHOULD queries. Higher minima need the original multiplicities.
      let should_indices = self.get_clauses_idx(Occur::Should);

      if !should_indices.is_empty() && self.minimum_number_should_match <= 1 {
        #[cfg_attr(test, allow(clippy::mutable_key_type))]
        let mut should_clauses = HashMap::with_capacity(should_indices.len());

        for &idx in should_indices {
          let mut query = &self.clauses[idx].query;
          let mut boost = 1.0;

          while let Query::Boost(bq) = query {
            boost *= bq.get_boost() as f64;
            query = bq.get_query();
          }

          *should_clauses.entry(query).or_insert(0.0) += boost;
        }

        if should_clauses.len() != should_indices.len() {
          let mut builder = Builder::new();
          builder.set_minimum_number_should_match(self.minimum_number_should_match);

          for (query, boost) in should_clauses {
            let mut query = query.clone();
            let boost = boost as f32;
            if boost != 1.0 {
              query = Query::Boost(BoostQuery::new(query, boost)?);
            }
            builder.add(query, Occur::Should)?;
          }

          for clause in &self.clauses {
            if clause.occur != Occur::Should {
              let v = clause.clone();
              builder.add_clause(v)?;
            }
          }

          return Ok(Some(builder.build().into()));
        }
      }

      // Combine equal MUST clauses by summing their effective boosts. The same documents
      // remain required and each repeated score contribution is retained.
      let must_indices = self.get_clauses_idx(Occur::Must);

      if !must_indices.is_empty() {
        #[cfg_attr(test, allow(clippy::mutable_key_type))]
        let mut must_clauses = HashMap::new();

        for &idx in must_indices {
          let mut query = &self.clauses[idx].query;
          let mut boost: f64 = 1.0;

          while let Query::Boost(bq) = query {
            boost *= bq.get_boost() as f64;
            query = bq.get_query();
          }

          *must_clauses.entry(query).or_insert(0.0) += boost;
        }

        if must_clauses.len() != must_indices.len() {
          let mut builder = Builder::new();
          builder.set_minimum_number_should_match(self.minimum_number_should_match);

          for (query, boost) in must_clauses {
            let mut query = query.clone();
            let boost = boost as f32;
            if boost != 1.0 {
              query = Query::Boost(BoostQuery::new(query, boost)?);
            }
            builder.add(query, Occur::Must)?;
          }

          for clause in &self.clauses {
            if clause.occur != Occur::Must {
              let v = clause.clone();
              builder.add_clause(v)?;
            }
          }

          return Ok(Some(builder.build().into()));
        }
      }

      // With exactly one MUST clause matching all documents and at least one filter,
      // move its constant score onto the filtered set. Optional scoring clauses can remain.
      {
        let must_indices = self.get_clauses_idx(Occur::Must);
        let filter_indices = self.get_clauses_idx(Occur::Filter);

        if must_indices.len() == 1 && !filter_indices.is_empty() {
          let mut must = &self.clauses[must_indices[0]].query;
          let mut boost = 1.0f32;

          if let Query::Boost(bq) = must {
            boost = bq.get_boost();
            must = bq.get_query();
          }

          if matches!(must, Query::MatchAllDocs(_)) {
            // Build the filtered set from FILTER and MUST_NOT clauses alone.
            let mut builder = Builder::new();
            for clause in &self.clauses {
              match clause.occur {
                Occur::Filter | Occur::MustNot => {
                  let v = clause.clone();
                  builder.add_clause(v)?;
                },
                Occur::Must | Occur::Should => {
                  // The constant-score wrapper replaces the match-all MUST. Preserve its boost.
                },
              }
            }

            let mut rewritten = builder.build().into();
            rewritten = Query::ConstantScore(ConstantScoreQuery::new(rewritten));

            if boost != 1.0 {
              rewritten = Query::Boost(BoostQuery::new(rewritten, boost)?);
            }

            // Restore the optional clauses and their original minimum outside the constant score.
            let mut builder = Builder::new();
            builder.set_minimum_number_should_match(self.get_minimum_number_should_match());
            builder.add(rewritten, Occur::Must)?;

            let should_indices = self.get_clauses_idx(Occur::Should);
            for &idx in should_indices {
              let v = self.clauses[idx].clone();
              debug_assert!(!matches!(v.query, Query::Dummy(_)));
              builder.add(v.query, Occur::Should)?;
            }

            return Ok(Some(builder.build().into()));
          }
        }
      }

      // Expose nested pure disjunctions to block-max WAND when the outer minimum is at
      // most one. With a higher minimum, flattening could let one group count several times.
      if self.minimum_number_should_match <= 1 {
        let mut clauses: SmallVec<(&Query, Occur), 4> = SmallVec::with_capacity(self.clauses.len());
        let mut add_clause = |query, occur| {
          if clauses.len() >= get_max_clause_count() {
            return Err(LuceneError::too_many_clauses(""));
          }
          clauses.push((query, occur));
          Ok(())
        };
        let mut actually_rewritten = false;

        for clause in &self.clauses {
          if clause.occur == Occur::Should {
            if let Query::Boolean(inner) = &clause.query {
              if inner.is_pure_disjunction() {
                actually_rewritten = true;
                for inner_clause in inner.clauses.iter() {
                  add_clause(&inner_clause.query, inner_clause.occur)?;
                }
              } else {
                add_clause(&clause.query, clause.occur)?;
              }
            } else {
              add_clause(&clause.query, clause.occur)?;
            }
          } else {
            add_clause(&clause.query, clause.occur)?;
          }
        }

        if actually_rewritten {
          let clauses = clauses
            .into_iter()
            .map(|(query, occur)| BooleanClause::new(query.clone(), occur))
            .collect();
          return Ok(Some(
            BooleanQuery::new(self.minimum_number_should_match, clauses).into(),
          ));
        }
      }

      // Inline required Boolean children with no optional clauses or minimum. The block-max
      // conjunction scorer can then consider all required clauses together.
      {
        let mut clauses: SmallVec<(&Query, Occur), 4> = SmallVec::with_capacity(self.clauses.len());
        let mut add_clause = |query, occur| {
          if clauses.len() >= get_max_clause_count() {
            return Err(LuceneError::too_many_clauses(""));
          }
          clauses.push((query, occur));
          Ok(())
        };
        let mut actually_rewritten = false;

        for outer_clause in &self.clauses {
          if outer_clause.is_required() {
            if let Query::Boolean(inner_query) = &outer_clause.query {
              // An inner pure negation matches nothing. Inlining its exclusions alone would
              // change that meaning. Recursive rewriting should already have replaced it with
              // a no-match query.
              debug_assert!(
                inner_query.get_clauses_idx(Occur::MustNot).len() != inner_query.clauses.len()
              );

              let inner_should_len = inner_query.get_clauses_idx(Occur::Should).len();

              if inner_query.get_minimum_number_should_match() == 0 && inner_should_len == 0 {
                actually_rewritten = true;

                for inner_clause in &inner_query.clauses {
                  let inner_occur = inner_clause.occur;

                  if inner_occur == Occur::Filter
                    || inner_occur == Occur::MustNot
                    || outer_clause.occur == Occur::Must
                  {
                    add_clause(&inner_clause.query, inner_clause.occur)?;
                  } else {
                    debug_assert!(outer_clause.occur == Occur::Filter);
                    debug_assert!(inner_occur == Occur::Must);
                    // A MUST inside an outer FILTER remains required but must not contribute a score.
                    add_clause(&inner_clause.query, Occur::Filter)?;
                  }
                }
              } else {
                add_clause(&outer_clause.query, outer_clause.occur)?;
              }
            } else {
              add_clause(&outer_clause.query, outer_clause.occur)?;
            }
          } else {
            add_clause(&outer_clause.query, outer_clause.occur)?;
          }
        }

        if actually_rewritten {
          let clauses = clauses
            .into_iter()
            .map(|(query, occur)| BooleanClause::new(query.clone(), occur))
            .collect();
          return Ok(Some(
            BooleanQuery::new(self.minimum_number_should_match, clauses).into(),
          ));
        }
      }
      // Check the optional minimum after flattening. Too few alternatives make a match
      // impossible. If exactly the required number remain, promote all of them to MUST.
      {
        let should_indices = self.get_clauses_idx(Occur::Should);
        let should_len = should_indices.len() as i64;

        if should_len < i64::from(self.minimum_number_should_match) {
          return Ok(Some(
            MatchNoDocsQuery::with_reason("SHOULD clause count less than minimumNumberShouldMatch")
              .into(),
          ));
        }

        if should_len > 0 && should_len == i64::from(self.minimum_number_should_match) {
          let mut builder = Builder::new();

          for clause in &self.clauses {
            let v = clause.clone();
            if v.occur == Occur::Should {
              builder.add(v.query, Occur::Must)?;
            } else {
              builder.add_clause(v)?;
            }
          }

          return Ok(Some(builder.build().into()));
        }
      }
      // If the only MUST is a disjunction and the outer query has no SHOULD clauses,
      // inline its alternatives. Require at least one even if the inner minimum was zero.
      {
        let should_indices = self.get_clauses_idx(Occur::Should);
        let must_indices = self.get_clauses_idx(Occur::Must);

        if should_indices.is_empty() && must_indices.len() == 1 {
          let must_clause = &self.clauses[must_indices[0]];
          if let Query::Boolean(inner) = &must_clause.query {
            let inner_should_len = inner.get_clauses_idx(Occur::Should).len();

            if inner.clauses.len() == inner_should_len {
              let mut rewritten = Builder::new();

              for clause in &self.clauses {
                if clause.occur != Occur::Must {
                  rewritten.add_clause(clause.clone())?;
                }
              }

              for inner_clause in &inner.clauses {
                rewritten.add_clause(inner_clause.clone())?;
              }

              let msm = inner.get_minimum_number_should_match().max(1);
              rewritten.set_minimum_number_should_match(msm);

              return Ok(Some(rewritten.build().into()));
            }
          }
        }
      }
      Ok(None)
    };
    rewrite_non_recursive()
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    let query = self.into();
    let mut sub_visitor = visitor.get_sub_visitor(Occur::Must, query);
    for occur in [Occur::Must, Occur::Filter, Occur::Should, Occur::MustNot] {
      let clause_indices = self.get_clauses_idx(occur);
      if !clause_indices.is_empty() {
        if occur == Occur::Must {
          for index in clause_indices {
            self.clauses[*index].query.visit(&mut sub_visitor)?;
          }
        } else {
          let mut visitor = sub_visitor.get_sub_visitor(occur, query);
          for index in clause_indices {
            self.clauses[*index].query.visit(&mut visitor)?;
          }
        }
      }
    }
    Ok(())
  }
}

/// Builds a Boolean query from clauses and an optional-match minimum.
#[derive(Clone)]
pub struct Builder {
  minimum_number_should_match: i32,
  pub(crate) clauses: Vec<BooleanClause>,
}
impl Default for Builder {
  fn default() -> Self {
    Self::new()
  }
}

impl Builder {
  /// Starts with no clauses and no explicit minimum for optional matches.
  pub fn new() -> Builder {
    Builder {
      minimum_number_should_match: 0,
      clauses: Vec::new(),
    }
  }
  /// Sets the minimum number of matching [`Occur::Should`] clauses. Required and prohibited
  /// clauses are evaluated independently and do not count toward this minimum.
  ///
  /// The default is zero. Without a required clause, at least one optional clause must
  /// match even when the configured minimum is zero.
  pub fn set_minimum_number_should_match(&mut self, min: i32) -> &mut Self {
    self.minimum_number_should_match = min;
    self
  }

  /// Appends a clause in caller order. The order is preserved for display and iteration
  /// and does not affect which documents match.
  ///
  /// # Errors
  /// Returns [`LuceneErrorKind::TooManyClauses`](crate::core::util::error::lucene_error::LuceneErrorKind::TooManyClauses)
  /// before appending if this would exceed the configured limit.
  pub fn add_clause(&mut self, clause: BooleanClause) -> Result<&mut Self> {
    // IndexSearcher::rewrite checks the full query tree. Check this builder’s local limit
    // before pushing so a runaway rewrite cannot keep growing one Boolean query.
    if self.clauses.len() >= get_max_clause_count() {
      return Err(LuceneError::too_many_clauses(""));
    }
    self.clauses.push(clause);
    Ok(self)
  }
  /// Collects an array, vector or iterator of clauses and appends them in iteration order.
  /// The whole batch is checked before the builder changes.
  ///
  /// # Errors
  /// Returns [`LuceneErrorKind::TooManyClauses`](crate::core::util::error::lucene_error::LuceneErrorKind::TooManyClauses)
  /// if the combined count would exceed the configured limit.
  pub fn add_all<I>(&mut self, collection: I) -> Result<&mut Self>
  where
    I: IntoIterator<Item = BooleanClause>,
  {
    let collection: Vec<BooleanClause> = collection.into_iter().collect();
    let len = collection.len();

    if self.clauses.len() + len > get_max_clause_count() {
      return Err(LuceneError::too_many_clauses(""));
    }
    self.clauses.extend(collection);
    Ok(self)
  }
  /// Converts `query` to a clause with the given occurrence and appends it in caller order.
  ///
  /// # Errors
  /// Propagates the clause-limit error from [`Self::add_clause`].
  pub fn add<Q>(&mut self, query: Q, occur: Occur) -> Result<&mut Self>
  where
    Q: IntoQuery,
  {
    self.add_clause(BooleanClause::new(query, occur))
  }

  /// Consumes the builder to create a [`BooleanQuery`].
  pub fn build(self) -> BooleanQuery {
    BooleanQuery::new(self.minimum_number_should_match, self.clauses)
  }
}

impl crate::core::util::accountable::Accountable for BooleanQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
