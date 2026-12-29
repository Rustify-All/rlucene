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
use super::query_term_extractor::QueryTermExtractor;
use super::scorer::Scorer;
use super::text_fragment::TextFragment;
use super::weighted_term::WeightedTerm;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::index_reader::IndexReader;
use crate::core::search::query::IntoQuery;
use crate::core::util::attribute_source::{AttributeKey, Attributes};
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::{HashMap, HashSet};

/// A [`Scorer`] that scores fragments by the number of unique query terms found.
/// Uses [`QueryTermExtractor`] to determine the query terms and their boosts.
// TODO: Provide an option to boost fragments near the beginning of the
// document based on fragment.get_frag_num().
pub struct QueryTermScorer {
  current_text_fragment: Option<usize>,
  unique_terms_in_fragment: Option<HashSet<String>>,
  total_score: f32,
  max_term_weight: f32,
  terms_to_find: HashMap<String, WeightedTerm>,
  term_att_bound: bool,
}

impl QueryTermScorer {
  /// Uses `query`. Ideally, call [`IndexSearcher::rewrite`](crate::core::search::index_searcher::IndexSearcher::rewrite)
  /// before passing it to the scorer and searcher.
  pub fn new<Q: IntoQuery>(query: Q) -> Result<Self> {
    Ok(Self::from_weighted_terms(QueryTermExtractor::get_terms(
      &query.into_query(),
    )?))
  }

  /// Matches terms from `query` in `field_name`. Ideally, rewrite the query
  /// before passing it to the scorer and searcher.
  pub fn with_field<Q: IntoQuery>(query: Q, field_name: Option<&str>) -> Result<Self> {
    Ok(Self::from_weighted_terms(
      QueryTermExtractor::get_terms_for_field(&query.into_query(), false, field_name)?,
    ))
  }

  /// Ideally, rewrite `query` before passing it to the scorer and searcher.
  /// Uses `reader` to calculate inverse document frequency (IDF) for `field_name`. IDF can improve
  /// fragment scores and control graded highlights such as font color intensity.
  pub fn with_reader<Q: IntoQuery, R: IndexReader>(
    query: Q,
    reader: R,
    field_name: Option<&str>,
  ) -> Result<Self> {
    Ok(Self::from_weighted_terms(
      QueryTermExtractor::get_idf_weighted_terms(&query.into_query(), &reader, field_name)?,
    ))
  }

  pub fn from_weighted_terms<I: IntoIterator<Item = WeightedTerm>>(weighted_terms: I) -> Self {
    let mut terms_to_find: HashMap<String, WeightedTerm> = HashMap::new();
    let mut max_term_weight = 0.0;
    for weighted_term in weighted_terms {
      let existing_term = terms_to_find.get(weighted_term.get_term());
      if existing_term.is_none_or(|existing| existing.weight < weighted_term.weight) {
        // If a term is defined more than once, always use the highest scoring weight.
        let weight = weighted_term.get_weight();
        terms_to_find.insert(weighted_term.get_term().to_owned(), weighted_term);
        max_term_weight = CoreHelper::max_f32(max_term_weight, weight);
      }
    }
    Self {
      current_text_fragment: None,
      unique_terms_in_fragment: None,
      total_score: 0.0,
      max_term_weight,
      terms_to_find,
      term_att_bound: false,
    }
  }
}

impl Scorer for QueryTermScorer {
  type Stream<TS: TokenStream<Attrs = Attributes>> = TS;

  // See Scorer::init.
  fn init<TS: TokenStream<Attrs = Attributes>>(
    &mut self,
    mut token_stream: TS,
  ) -> Result<(Option<TS>, Self::Stream<TS>)> {
    token_stream
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    self.term_att_bound = true;
    Ok((None, token_stream))
  }

  // See Scorer::start_fragment.
  fn start_fragment(&mut self, new_fragment: &TextFragment<&str>) {
    self.unique_terms_in_fragment = Some(HashSet::new());
    self.current_text_fragment = Some(new_fragment.get_frag_num());
    self.total_score = 0.0;
  }

  // See Scorer::get_token_score.
  fn get_token_score(&mut self, attributes: &mut Attributes) -> Result<f32> {
    if !self.term_att_bound {
      return Err(LuceneError::illegal_state(
        "init must be called before scoring a token",
      ));
    }
    let (length, buffer) = attributes.char_term_buffer()?;
    let term_text: String = buffer[..length].iter().collect();

    let Some(query_term) = self.terms_to_find.get(&term_text) else {
      // Not a query term.
      return Ok(0.0);
    };
    // Found a query term. Is this its first occurrence in this fragment?
    let unique_terms = self.unique_terms_in_fragment.as_mut().ok_or_else(|| {
      LuceneError::illegal_state("start_fragment must be called before scoring a query term")
    })?;
    if !unique_terms.contains(&term_text) {
      self.total_score += query_term.get_weight();
      unique_terms.insert(term_text);
    }
    Ok(query_term.get_weight())
  }

  // See Scorer::get_fragment_score.
  fn get_fragment_score(&self) -> f32 {
    self.total_score
  }
}

impl QueryTermScorer {
  /// Called after all fragments have been processed.
  pub fn all_fragments_processed(&mut self) {
    // This scorer has no special operations to perform at the end of processing.
  }

  /// The highest term weight, useful for setting the top end of a
  /// [`GradientFormatter`](super::gradient_formatter::GradientFormatter) color scale.
  pub fn get_max_term_weight(&self) -> f32 {
    self.max_term_weight
  }
}
