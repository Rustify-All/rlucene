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
use super::weighted_term::WeightedTerm;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::query::{QueryBase, QueryRef};
use crate::core::search::query_visitor::{EMPTY_VISITOR, EmptyQueryVisitor, QueryVisitor};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::borrow::Borrow;

/// Extracts the terms used in a query and their weights. MultiTermQuery,
/// TermRangeQuery and PrefixQuery must be rewritten first to obtain the
/// expanded terms.
pub struct QueryTermExtractor;

impl QueryTermExtractor {
  /// Extracts the term texts of a query and their weights.
  pub fn get_terms<Q: QueryBase>(query: &Q) -> Result<Vec<WeightedTerm>> {
    Self::get_terms_with_prohibited(query, false)
  }

  /// Weights query terms by inverse document frequency in the specified field.
  /// IDF can improve fragment scores and control graded highlights, for instance
  /// the intensity of the font color.
  /// A document frequency lookup needs a field name. If extraction finds
  /// any terms, passing `None` results in an illegal argument error.
  pub fn get_idf_weighted_terms<Q: QueryBase, R: IndexReader>(
    query: &Q,
    reader: &R,
    field_name: Option<&str>,
  ) -> Result<Vec<WeightedTerm>> {
    let mut terms = Self::get_terms_for_field(query, false, field_name)?;
    let total_num_docs = reader.max_doc()?;
    for term in &mut terms {
      // Term requires a field in Rust. A null field is distinct from an empty one.
      let field = field_name.ok_or_else(|| {
        LuceneError::illegal_argument(
          "a field name is required to look up a term's document frequency",
        )
      })?;
      match reader.doc_freq(&Term::from_text(field, &term.term)) {
        Ok(doc_freq) => {
          // IDF algorithm taken from ClassicSimilarity.
          let idf =
            ((f64::from(total_num_docs) / f64::from(doc_freq.wrapping_add(1))).ln() + 1.0) as f32;
          term.weight *= idf;
        },
        Err(error) if error.is_io_error() => {
          // Ignore this term's IOException.
        },
        Err(error) => return Err(error),
      }
    }
    Ok(terms)
  }

  /// Filters terms by field, optionally including prohibited terms.
  /// A missing field selects all fields.
  pub fn get_terms_for_field<Q: QueryBase>(
    query: &Q,
    prohibited: bool,
    field_name: Option<&str>,
  ) -> Result<Vec<WeightedTerm>> {
    // Each new WeightedTerm has distinct identity in Java's HashSet, even
    // when both its text and its weight have already been seen.
    let mut terms = Vec::new();
    let field_selector = field_name;
    query.visit(&mut BoostedTermExtractor::new(
      1.0,
      &mut terms,
      prohibited,
      field_selector,
    ))?;
    Ok(terms)
  }

  /// Extracts the term texts and weights, optionally including prohibited terms.
  pub fn get_terms_with_prohibited<Q: QueryBase>(
    query: &Q,
    prohibited: bool,
  ) -> Result<Vec<WeightedTerm>> {
    Self::get_terms_for_field(query, prohibited, None)
  }
}

enum BoostedTermExtractor<'a> {
  Extractor {
    boost: f32,
    terms: &'a mut Vec<WeightedTerm>,
    include_prohibited: bool,
    field_selector: Option<&'a str>,
  },
  Empty(EmptyQueryVisitor),
}

impl<'a> BoostedTermExtractor<'a> {
  fn new(
    boost: f32,
    terms: &'a mut Vec<WeightedTerm>,
    include_prohibited: bool,
    field_selector: Option<&'a str>,
  ) -> Self {
    Self::Extractor {
      boost,
      terms,
      include_prohibited,
      field_selector,
    }
  }
}

impl QueryVisitor for BoostedTermExtractor<'_> {
  type SubVisitor<'a>
    = BoostedTermExtractor<'a>
  where
    Self: 'a;

  fn accept_field(&self, field: &str) -> bool {
    self.accept_optional_field(Some(field))
  }

  fn accept_optional_field(&self, field: Option<&str>) -> bool {
    match self {
      Self::Extractor { field_selector, .. } => {
        field_selector.is_none() || *field_selector == field
      },
      Self::Empty(visitor) => visitor.accept_optional_field(field),
    }
  }

  fn consume_terms<T: Borrow<Term>>(&mut self, _query: QueryRef<'_>, terms: &[T]) -> Result<()> {
    if let Self::Extractor {
      boost,
      terms: collected,
      ..
    } = self
    {
      for term in terms {
        let term = Borrow::<Term>::borrow(term);
        collected.push(WeightedTerm::new(*boost, term.text()?));
      }
    }
    Ok(())
  }

  fn get_sub_visitor<'a>(&'a mut self, occur: Occur, parent: QueryRef<'_>) -> Self::SubVisitor<'a> {
    let Self::Extractor {
      boost,
      terms,
      include_prohibited,
      field_selector,
    } = self
    else {
      return BoostedTermExtractor::Empty(EMPTY_VISITOR);
    };
    if let QueryRef::Boost(query) = parent {
      let new_boost = *boost * query.get_boost();
      return BoostedTermExtractor::new(new_boost, terms, *include_prohibited, *field_selector);
    }
    if occur == Occur::MustNot && !*include_prohibited {
      return BoostedTermExtractor::Empty(EMPTY_VISITOR);
    }
    // Reborrow the same collector for Java's return this.
    BoostedTermExtractor::new(*boost, terms, *include_prohibited, *field_selector)
  }
}
