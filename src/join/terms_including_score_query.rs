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
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::NONE;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode as SearchScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::number::format_java_float;
use crate::core::util::ram_usage_estimator::{size_of_string, size_of_vec};
use crate::join::ScoreMode;
use crate::join::terms_query::{JoinTerms, TermsQuery};
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone)]
pub struct TermsIncludingScoreQuery {
  score_mode: ScoreMode,
  to_field: String,
  multiple_values_per_document: bool,
  terms: Arc<JoinTerms>,
  scores: Arc<Vec<f32>>,

  // Include the source in equality and hashing, and pass it on to the unscored query.
  from_query: Box<Query>,
  from_field: String,
  // Keep only the context ID so the query does not retain index readers.
  top_reader_context_id: Identity,
  // Cache the memory estimate, including the term and score storage.
  ram_bytes_used: i64,
  id: Identity,
}

impl TermsIncludingScoreQuery {
  const BASE_RAM_BYTES: i64 = size_of::<Self>() as i64;

  #[allow(clippy::too_many_arguments)]
  pub(crate) fn new(
    score_mode: ScoreMode,
    to_field: String,
    multiple_values_per_document: bool,
    terms: Arc<JoinTerms>,
    scores: Vec<f32>,
    from_field: String,
    from_query: Box<Query>,
    index_reader_context_id: Identity,
  ) -> Result<Self> {
    let ram_bytes_used = Self::BASE_RAM_BYTES
      .saturating_add(size_of_string(&from_field))
      .saturating_add(from_query.ram_bytes_used()?)
      .saturating_add(size_of::<Vec<f32>>() as i64)
      .saturating_add(size_of_vec(&scores))
      .saturating_add(terms.ram_bytes_used()?)
      .saturating_add(size_of_string(&to_field));
    Ok(Self {
      score_mode,
      to_field,
      multiple_values_per_document,
      terms,
      scores: Arc::new(scores),
      from_field,
      from_query,
      top_reader_context_id: index_reader_context_id,
      ram_bytes_used,
      id: Identity::new(),
    })
  }
}

impl QueryBase for TermsIncludingScoreQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = QueryWeight<IRC, SIM>;

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "TermsIncludingScoreQuery{{field={};fromQuery={}}}",
      self.to_field,
      self.from_query.to_string("")?
    ))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(&self.to_field) {
      visitor.visit_leaf(self.into())?;
    }
    Ok(())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &SearchScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if !score_mode.needs_scores() {
      // We don't need scores, so switch to the unscored query.
      let terms_query = TermsQuery::new(
        self.to_field,
        self.terms,
        self.from_field,
        self.from_query,
        self.top_reader_context_id,
      )?;
      return searcher.rewrite(terms_query)?.create_weight(
        searcher,
        &SearchScoreMode::CompleteNoScores,
        boost,
      );
    }
    Ok(TermsIncludingScoreWeight { query: self, boost }.into())
  }
}

impl Debug for TermsIncludingScoreQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

impl PartialEq for TermsIncludingScoreQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl TermsIncludingScoreQuery {
  fn equals_to(&self, other: &Self) -> bool {
    self.score_mode == other.score_mode
      && self.to_field == other.to_field
      && self.from_field == other.from_field
      && self.from_query == other.from_query
      && self.top_reader_context_id == other.top_reader_context_id
  }
}

impl Eq for TermsIncludingScoreQuery {}

impl Hash for TermsIncludingScoreQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.score_mode.hash(state);
    self.to_field.hash(state);
    self.from_field.hash(state);
    self.from_query.hash(state);
    self.top_reader_context_id.hash(state);
  }
}

impl Accountable for TermsIncludingScoreQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(self.ram_bytes_used)
  }
}

impl HasIdentity for TermsIncludingScoreQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

pub struct TermsIncludingScoreWeight {
  query: TermsIncludingScoreQuery,
  boost: f32,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for TermsIncludingScoreWeight
{
  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    if let Some(terms) = context.reader().terms(&self.query.to_field)? {
      let mut segment_terms_enum = terms.iterator()?;
      let mut postings_enum = None;
      for &ord in self.query.terms.ords() {
        if segment_terms_enum.seek_exact(&self.query.terms.get(ord)?)? {
          let mut postings =
            segment_terms_enum.postings_with_flags(postings_enum, i32::from(NONE))?;
          if postings.advance(doc)? == doc {
            let score = self.query.scores[ord as usize];
            if self.boost == 1.0 {
              return Ok(Explanation::match_no_details(
                score,
                format!(
                  "Score based on join value {}",
                  segment_terms_enum.term()?.utf8_to_string()?
                ),
              ));
            } else {
              return Ok(Explanation::match_no_details(
                score * self.boost,
                format!(
                  "Score based on join value {}^{}",
                  segment_terms_enum.term()?.utf8_to_string()?,
                  format_java_float(self.boost)
                ),
              ));
            }
          }
          postings_enum = Some(postings);
        }
      }
    }
    Ok(Explanation::no_match_no_details("Not a match"))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  type ScorerSupplier = DefaultScorerSupplier<SVInOrderScorer>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(terms) = context.reader().terms(&self.query.to_field)? else {
      return Ok(None);
    };

    let cost = i64::from(context.reader().max_doc()?).wrapping_mul(terms.size()?);
    let segment_terms_enum = terms.iterator()?;
    let scorer = if self.query.multiple_values_per_document {
      SVInOrderScorer::new(
        &self.query,
        segment_terms_enum,
        context.reader().max_doc()?,
        cost,
        self.boost,
        MVInOrderScorer::fill_docs_and_scores,
      )?
    } else {
      SVInOrderScorer::new(
        &self.query,
        segment_terms_enum,
        context.reader().max_doc()?,
        cost,
        self.boost,
        SVInOrderScorer::fill_docs_and_scores,
      )?
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

impl<IRC: IndexReaderContext + 'static> SegmentCacheable<IRC> for TermsIncludingScoreWeight {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

// Both scorers use the same iterator after filling the matching documents and scores.
pub struct SVInOrderScorer {
  matching_docs_iterator: BitSetIterator<FixedBitSet>,
  scores: Vec<f32>,
  boost: f32,
}

impl SVInOrderScorer {
  fn new<T, F>(
    query: &TermsIncludingScoreQuery,
    terms_enum: T,
    max_doc: i32,
    cost: i64,
    boost: f32,
    fill_docs_and_scores: F,
  ) -> Result<Self>
  where
    T: TermsEnum,
    F: FnOnce(&TermsIncludingScoreQuery, &mut FixedBitSet, &mut [f32], T) -> Result<()>,
  {
    let mut matching_docs = FixedBitSet::new(max_doc as usize);
    let mut scores = vec![0.0; max_doc as usize];
    fill_docs_and_scores(query, &mut matching_docs, &mut scores, terms_enum)?;
    Ok(Self {
      matching_docs_iterator: BitSetIterator::new(matching_docs, cost)?,
      scores,
      boost,
    })
  }

  fn fill_docs_and_scores<T: TermsEnum>(
    query: &TermsIncludingScoreQuery,
    matching_docs: &mut FixedBitSet,
    scores: &mut [f32],
    mut terms_enum: T,
  ) -> Result<()> {
    let mut postings_enum = None;
    for &ord in query.terms.ords() {
      if terms_enum.seek_exact(&query.terms.get(ord)?)? {
        let mut postings = terms_enum.postings_with_flags(postings_enum, i32::from(NONE))?;
        let score = query.scores[ord as usize];
        let mut doc = postings.next_doc()?;
        while doc != NO_MORE_DOCS {
          matching_docs.set(doc as usize)?;
          // The single-valued path assumes one match per document. If several
          // terms match, each later term overwrites the previous score.
          scores[doc as usize] = score;
          doc = postings.next_doc()?;
        }
        postings_enum = Some(postings);
      }
    }
    Ok(())
  }
}

impl Scorable for SVInOrderScorer {
  type Child<'a> = DummyScorable;

  fn score(&mut self) -> Result<f32> {
    Ok(self.scores[self.doc_id() as usize] * self.boost)
  }

  fn cost(&self) -> Result<i64> {
    self.matching_docs_iterator.cost()
  }
}

impl FixedScore for SVInOrderScorer {}

impl Scorer for SVInOrderScorer {
  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.doc_id())
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}

impl DocIdSetIterator for SVInOrderScorer {
  fn doc_id(&self) -> i32 {
    self.matching_docs_iterator.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.matching_docs_iterator.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.matching_docs_iterator.advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.matching_docs_iterator.cost()
  }
}

impl DocIdSetIteratorExtensions for SVInOrderScorer {
  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    self.matching_docs_iterator.get_fixed_bit_set()
  }
}

impl BitSetIteratorAccess for SVInOrderScorer {
  fn is_bit_iter(&self) -> bool {
    self.matching_docs_iterator.is_bit_iter()
  }

  fn get(&self, index: usize) -> Result<bool> {
    self.matching_docs_iterator.get(index)
  }

  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.matching_docs_iterator.set_doc_id(doc);
    Ok(())
  }

  fn bit_set_length(&self) -> Result<usize> {
    self.matching_docs_iterator.bit_set_length()
  }
}

impl ApproximationDISI for SVInOrderScorer {
  fn approx_doc_id(&self) -> i32 {
    self.doc_id()
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    self.next_doc()
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.advance(target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.slow_advance(target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl ApproximationBitSetAccess for SVInOrderScorer {
  fn approx_is_bit_iter(&self) -> bool {
    self.is_bit_iter()
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    self.get(index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.set_doc_id(doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    self.bit_set_length()
  }
}

impl TwoPhaseIterator for SVInOrderScorer {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}

// A document can have more than one score from multiple related documents.
struct MVInOrderScorer;

impl MVInOrderScorer {
  fn fill_docs_and_scores<T: TermsEnum>(
    query: &TermsIncludingScoreQuery,
    matching_docs: &mut FixedBitSet,
    scores: &mut [f32],
    mut terms_enum: T,
  ) -> Result<()> {
    let mut postings_enum = None;
    for &ord in query.terms.ords() {
      if terms_enum.seek_exact(&query.terms.get(ord)?)? {
        let mut postings = terms_enum.postings_with_flags(postings_enum, i32::from(NONE))?;
        let score = query.scores[ord as usize];
        let mut doc = postings.next_doc()?;
        while doc != NO_MORE_DOCS {
          // For a multi-valued join the first matching term in sorted order
          // supplies the score, even if a later term has a higher score.
          if !matching_docs.get_and_set(doc as usize)? {
            scores[doc as usize] = score;
          }
          doc = postings.next_doc()?;
        }
        postings_enum = Some(postings);
      }
    }
    Ok(())
  }
}
