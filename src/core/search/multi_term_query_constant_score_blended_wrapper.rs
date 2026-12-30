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
use crate::core::index::BytesRefValue;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::{NONE, PostingsEnum};
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::index::terms::{Terms, TermsPosting};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::abstract_multi_term_query_constant_score_wrapper::{
  AbstractMultiTermQueryConstantScoreWrapper, RewritingWeight, RewritingWeightBase, TermAndState,
  WeightOrDocIdSetIterator, rewrite,
};
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::disi_priority_queue::DisiPriorityQueue;
use crate::core::search::disi_wrapper::DisiWrapper;
use crate::core::search::disjunction_disi_approximation::DisjunctionDISIApproximation;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, DocIdSetIteratorEnum2};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query::MultiTermQuerySet;
#[cfg(not(test))]
use crate::core::search::multi_term_query::dispatch_multi_term_query;
use crate::core::search::query::{QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::doc_id_set_builder::{DocIdSetBuilder, OwnedDocIdSetBuilderIterator};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use std::fmt::{Debug, Formatter};
use std::sync::Arc;

// In the large-expansion path, accumulate postings with document frequency
// at or below this threshold directly in the document-set builder.
const POSTINGS_PRE_PROCESS_THRESHOLD: i32 = 512;

/// Implements [`ConstantScoreBlendedRewrite`](crate::core::search::multi_term_query::ConstantScoreBlendedRewrite).
/// For a large expansion, keep a bounded heap of the costliest eligible postings
/// and merge the remaining postings in a document-set builder. Iterate their
/// union as a disjunction with a single constant score.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MultiTermQueryConstantScoreBlendedWrapper {
  base: AbstractMultiTermQueryConstantScoreWrapper,
}

impl MultiTermQueryConstantScoreBlendedWrapper {
  pub fn new<T: Into<MultiTermQuerySet>>(query: T) -> Self {
    Self {
      base: AbstractMultiTermQueryConstantScoreWrapper::new(query.into()),
    }
  }

  /// Returns the encapsulated query.
  pub fn get_query(&self) -> &MultiTermQuerySet {
    self.base.get_query()
  }

  /// Returns the field name for this query.
  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }
}

impl Debug for MultiTermQueryConstantScoreBlendedWrapper {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.base.fmt(f)
  }
}

impl HasIdentity for MultiTermQueryConstantScoreBlendedWrapper {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl Accountable for MultiTermQueryConstantScoreBlendedWrapper {
  fn ram_bytes_used(&self) -> Result<i64> {
    self.base.ram_bytes_used()
  }
}

impl QueryBase for MultiTermQueryConstantScoreBlendedWrapper {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    self.base.to_string(field)
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    self.base.visit(visitor, self.into())
  }

  fn create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    #[cfg(not(test))]
    let weight = dispatch_multi_term_query!(self.base.query, |query| {
      RewritingWeight::new(query, boost, *score_mode, BlendedRewritingWeight).into()
    });
    #[cfg(test)]
    let weight =
      RewritingWeight::new(self.base.query, boost, *score_mode, BlendedRewritingWeight).into();
    Ok(weight)
  }
}

#[derive(Default, Clone, Copy)]
pub struct BlendedRewritingWeight;

impl RewritingWeightBase for BlendedRewritingWeight {
  type Iter<T>
    = DisjunctionDISIApproximation<
    ConstantScoreScorer<
      crate::core::search::constant_score_scorer::DisiState<
        DocIdSetIteratorEnum2<OwnedDocIdSetBuilderIterator, TermsPosting<T>>,
      >,
    >,
  >
  where
    T: Terms,
    TermsPosting<T>: 'static;

  fn rewrite_inner<T, TE, IRC, SIM>(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    field_doc_count: i32,
    terms: &mut T,
    terms_enum: &mut TE,
    collected_terms: &[TermAndState],
    searcher: &IndexSearcher<IRC, SIM>,
    field: &str,
    score_mode: &ScoreMode,
    score: f32,
  ) -> Result<WeightOrDocIdSetIterator<IRC, Self::Iter<T>, SIM>>
  where
    SIM: Similarity,
    T: Terms,
    TE: rewrite::TermsEnum<PostingsEnum = TermsPosting<T>>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    TermsPosting<T>: 'static,
  {
    let max_doc = context.reader().max_doc()?;
    let mut other_terms = DocIdSetBuilder::from_terms(max_doc, terms)?;
    let mut high_frequency_terms = PriorityQueue::new(collected_terms.len(), PostingsEnumCmp)?;
    // Restore the saved prefix from term states using a second cursor. The
    // original enumerator is already positioned on the first unsaved term.
    let mut reuse = None;
    if !collected_terms.is_empty() {
      let mut terms_enum2 = terms.iterator()?;
      for t in collected_terms.iter() {
        terms_enum2.seek_exact_with_state(&t.term, &t.state)?;
        let reused = if let Some(cursor) = reuse.as_mut() {
          terms_enum2.try_reuse_postings(cursor, NONE as i32)?
        } else {
          false
        };
        if !reused {
          reuse = Some(terms_enum2.postings_with_flags(reuse.take(), NONE as i32)?);
        }
        if t.doc_freq <= POSTINGS_PRE_PROCESS_THRESHOLD {
          other_terms.add_disi(
            reuse
              .as_mut()
              .ok_or_else(|| LuceneError::illegal_state("missing postings cursor"))?,
          )?;
        } else {
          // The queued postings have not been consumed, so they cannot be reused.
          high_frequency_terms.add(
            reuse
              .take()
              .ok_or_else(|| LuceneError::illegal_state("missing postings cursor"))?,
          )?;
        }
      }
    }
    // Process the current unsaved term before advancing the original enumerator.
    loop {
      let reused = if let Some(cursor) = reuse.as_mut() {
        terms_enum.try_reuse_postings(cursor, NONE as i32)?
      } else {
        false
      };
      if !reused {
        reuse = Some(terms_enum.postings_with_flags(reuse.take(), NONE as i32)?);
      }
      // A term covering every document with a field value makes all other terms redundant.
      let doc_freq = terms_enum.doc_freq()?;

      if field_doc_count == doc_freq {
        let mut term_states = TermStates::new(searcher.get_top_reader_context())?;
        term_states.register_with_stats(
          terms_enum.term_state()?,
          context.ord,
          doc_freq,
          terms_enum.total_term_freq()?,
        );

        let term = Term::new(field, terms_enum.term()?.into_owned());
        let tq = TermQuery::with_term_state(term, Some(Arc::new(term_states)));
        let q = ConstantScoreQuery::new(tq);

        let rewritten = searcher.rewrite(q)?;
        let weight = rewritten.create_weight(searcher, score_mode, score)?;
        return Ok(WeightOrDocIdSetIterator::Weight(weight));
      }

      if doc_freq <= POSTINGS_PRE_PROCESS_THRESHOLD {
        other_terms.add_disi(
          reuse
            .as_mut()
            .ok_or_else(|| LuceneError::illegal_state("missing postings cursor"))?,
        )?;
      } else {
        let postings = reuse
          .take()
          .ok_or_else(|| LuceneError::illegal_state("missing postings cursor"))?;
        let mut dropped = high_frequency_terms.insert_with_overflow(postings)?;
        if let Some(postings) = &mut dropped {
          other_terms.add_disi(postings)?;
        }
        // A posting returned by insert_with_overflow has been consumed into
        // the builder, whether evicted from the heap or rejected on insertion.
        reuse = dropped;
      }

      if terms_enum.next()?.is_none() {
        break;
      }
    }
    let size = high_frequency_terms.size() + 1;
    let mut subs = DisiPriorityQueue::new(size);

    let mut all_scorers = Vec::with_capacity(size);
    for (idx, pe) in high_frequency_terms.iter().enumerate() {
      let scorer = wrap_with_dummy_scorer(DocIdSetIteratorEnum2::B(pe));
      all_scorers.push(DisiWrapper::new(scorer)?);
      subs.add(idx, all_scorers.as_slice());
    }
    let scorer = wrap_with_dummy_scorer(DocIdSetIteratorEnum2::A(other_terms.build_iterator()?));
    all_scorers.push(DisiWrapper::new(scorer)?);
    let len = all_scorers.len() - 1;
    subs.add(len, all_scorers.as_slice());
    let v =
      WeightOrDocIdSetIterator::Iterator(DisjunctionDISIApproximation::new(subs, all_scorers)?);
    Ok(v)
  }
}

/// Wrap a DISI with a "dummy" scorer so we can directly reuse [`DisiWrapper`] and
/// [`DisjunctionDISIApproximation`] without modification.
///
/// This is merely a convenient vehicle to place the DISI into the priority queue
/// consumed by [`DisjunctionDISIApproximation`].
///
/// The actual [`Scorer`](crate::core::search::scorer::Scorer) ultimately returned by the weight provides the real constant
/// boost and reflects the effective score mode.
fn wrap_with_dummy_scorer<D>(
  disi: D,
) -> ConstantScoreScorer<crate::core::search::constant_score_scorer::DisiState<D>>
where
  D: DocIdSetIterator,
{
  // The final weight supplies the score. Use a plain iterator here to avoid a redundant
  // competitive-score wrapper.
  ConstantScoreScorer::from_plain_disi(1.0f32, disi)
}

struct PostingsEnumCmp;

impl<PE: PostingsEnum> Compare<PE> for PostingsEnumCmp {
  fn less_than(&self, a: &PE, b: &PE) -> Result<bool> {
    Ok(a.cost()? < b.cost()?)
  }
}
