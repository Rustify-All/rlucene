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
use crate::core::index::postings_enum::NONE;
use crate::core::index::term::Term;
use crate::core::index::term_states::TermStates;
use crate::core::index::terms::{Terms, TermsPosting};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::abstract_multi_term_query_constant_score_wrapper::{
  MultiTermRewritingWeight, RewritingWeight, RewritingWeightBase, TermAndState,
  WeightOrDocIdSetIterator,
};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query::{
  MultiTermQuery, MultiTermQuerySet, dispatch_multi_term_query,
};
use crate::core::search::query::QueryBase;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::util::HasIdentity;
use crate::core::util::doc_id_set_builder::{DocIdSetBuilder, OwnedDocIdSetBuilderIterator};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{Debug, Formatter};
use std::hash::Hash;
use std::sync::Arc;

/// This struct implements the logic behind [`MultiTermQuery::ConstantScoreRewrite`](crate::core::search::multi_term_query::MultiTermQuery::ConstantScoreRewrite).
///
/// It attempts to rewrite per-segment into a boolean query that produces a
/// constant score. If that is not possible, it falls back to accumulating
/// matches into a bit set and building a [`Scorer`](crate::core::search::scorer::Scorer) on top of that bit set.
#[derive(Clone)]
pub struct MultiTermQueryConstantScoreWrapper {
  q: MultiTermQuerySet,
  id: Identity,
}
impl MultiTermQueryConstantScoreWrapper {
  pub fn new<T>(q: T) -> Self
  where
    T: Into<MultiTermQuerySet>,
  {
    Self {
      q: q.into(),
      id: Identity::new(),
    }
  }
}

impl Debug for MultiTermQueryConstantScoreWrapper {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self.to_string("") {
      Ok(s) => write!(f, "{}", s),
      Err(_) => Err(std::fmt::Error),
    }
  }
}

impl HasIdentity for MultiTermQueryConstantScoreWrapper {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl QueryBase for MultiTermQueryConstantScoreWrapper {
  type Weight<IRC, SIM>
    = MultiTermRewritingWeight
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    self.q.to_string(field)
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
    Self: Sized,
  {
    let sub = StandardRewritingWeight;
    match self.q {
      MultiTermQuerySet::Prefix(q) => Ok(MultiTermRewritingWeight::Prefix(RewritingWeight::new(
        boost,
        *score_mode,
        q,
        sub.into(),
      ))),
      MultiTermQuerySet::TermRange(q) => Ok(MultiTermRewritingWeight::TermRange(
        RewritingWeight::new(boost, *score_mode, q, sub.into()),
      )),
      MultiTermQuerySet::Automaton(q) => Ok(MultiTermRewritingWeight::Automaton(
        RewritingWeight::new(boost, *score_mode, q, sub.into()),
      )),
      MultiTermQuerySet::Fuzzy(q) => Ok(MultiTermRewritingWeight::Fuzzy(RewritingWeight::new(
        boost,
        *score_mode,
        q,
        sub.into(),
      ))),
      MultiTermQuerySet::TermInSet(q) => Ok(MultiTermRewritingWeight::TermInSet(
        RewritingWeight::new(boost, *score_mode, q, sub.into()),
      )),
      MultiTermQuerySet::Wildcard(q) => Ok(MultiTermRewritingWeight::Wildcard(
        RewritingWeight::new(boost, *score_mode, q, sub.into()),
      )),
      MultiTermQuerySet::Regexp(q) => Ok(MultiTermRewritingWeight::Regexp(RewritingWeight::new(
        boost,
        *score_mode,
        q,
        sub.into(),
      ))),
      #[cfg(test)]
      MultiTermQuerySet::BoostChecking(q) => Ok(MultiTermRewritingWeight::BoostChecking(
        RewritingWeight::new(boost, *score_mode, q, sub.into()),
      )),
      #[cfg(test)]
      MultiTermQuerySet::DumbPrefix(q) => Ok(MultiTermRewritingWeight::DumbPrefix(
        RewritingWeight::new(boost, *score_mode, q, sub.into()),
      )),
      #[cfg(test)]
      MultiTermQuerySet::DumbRegexp(q) => Ok(MultiTermRewritingWeight::DumbRegexp(
        RewritingWeight::new(boost, *score_mode, q, sub.into()),
      )),
    }
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    let field = dispatch_multi_term_query!(&self.q, |query| query.get_field());
    if visitor.accept_field(field) {
      let query = self.into();
      let mut visitor = visitor.get_sub_visitor(Occur::Filter, query);
      self.q.visit(&mut visitor)?;
    }
    Ok(())
  }
}
impl Hash for MultiTermQueryConstantScoreWrapper {
  fn hash<H>(&self, state: &mut H)
  where
    H: std::hash::Hasher,
  {
    self.q.hash(state);
  }
}
impl PartialEq for MultiTermQueryConstantScoreWrapper {
  fn eq(&self, other: &Self) -> bool {
    self.q == other.q
  }
}
impl Eq for MultiTermQueryConstantScoreWrapper {}
#[derive(Default, Clone)]
pub struct StandardRewritingWeight;
impl RewritingWeightBase for StandardRewritingWeight {
  type Iter<T>
    = OwnedDocIdSetBuilderIterator
  where
    T: Terms,
    TermsPosting<T>: 'static;

  fn rewrite_inner<T, TE, IRC, SIM>(
    &self,
    field_doc_count: i32,
    terms: &mut T,
    terms_enum: &mut TE,
    collected_terms: &[TermAndState],
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
    field: &str,
    score_mode: &ScoreMode,
    score: f32,
  ) -> Result<WeightOrDocIdSetIterator<IRC, Self::Iter<T>, SIM>>
  where
    SIM: Similarity,
    T: Terms,
    TE: TermsEnum<PostingsEnum = <T::TermsEnum as TermsEnum>::PostingsEnum>,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    TermsPosting<T>: 'static,
  {
    let max_doc = context.reader().max_doc()?;
    let mut builder = DocIdSetBuilder::from_terms(max_doc, terms)?;

    let mut docs: Option<TermsPosting<T>> = None;

    // Handle the already-collected terms:
    if !collected_terms.is_empty() {
      let mut terms_enum2 = terms.iterator()?;
      for t in collected_terms.iter() {
        terms_enum2.seek_exact_with_state(&t.term, &t.state)?;
        let reused = if let Some(cursor) = docs.as_mut() {
          terms_enum2.try_reuse_postings(cursor, NONE as i32)?
        } else {
          false
        };
        if !reused {
          docs = Some(terms_enum2.postings_with_flags(docs.take(), NONE as i32)?);
        }
        builder.add_disi(
          docs
            .as_mut()
            .ok_or_else(|| LuceneError::illegal_state("missing postings cursor"))?,
        )?;
      }
    }

    // Then keep filling the bit set with remaining terms:
    loop {
      let reused = if let Some(cursor) = docs.as_mut() {
        terms_enum.try_reuse_postings(cursor, NONE as i32)?
      } else {
        false
      };
      if !reused {
        docs = Some(terms_enum.postings_with_flags(docs.take(), NONE as i32)?);
      }
      // If a term contains all docs with a value for the specified field, we can discard the
      // other terms and just use the dense term's postings:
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
        return Ok(WeightOrDocIdSetIterator::from_weight(weight));
      }

      builder.add_disi(
        docs
          .as_mut()
          .ok_or_else(|| LuceneError::illegal_state("missing postings cursor"))?,
      )?;

      if terms_enum.next()?.is_none() {
        break;
      }
    }

    let iterator = builder.build_iterator()?;

    Ok(WeightOrDocIdSetIterator::from_iterator(iterator))
  }
}

impl crate::core::util::accountable::Accountable for MultiTermQueryConstantScoreWrapper {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
