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
  AbstractMultiTermQueryConstantScoreWrapper, RewritingWeight, RewritingWeightBase, TermAndState,
  WeightOrDocIdSetIterator, rewrite,
};
use crate::core::search::constant_score_query::ConstantScoreQuery;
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
use std::fmt::{Debug, Formatter};
use std::sync::Arc;

/// Implements [`ConstantScoreRewrite`](crate::core::search::multi_term_query::ConstantScoreRewrite).
/// The shared rewrite first attempts a small Boolean query per leaf. On larger
/// expansions the document-set builder combines the postings and supplies an
/// iterator over either sparse document IDs or a bit set.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MultiTermQueryConstantScoreWrapper {
  base: AbstractMultiTermQueryConstantScoreWrapper,
}

impl MultiTermQueryConstantScoreWrapper {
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

impl Debug for MultiTermQueryConstantScoreWrapper {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.base.fmt(f)
  }
}

impl HasIdentity for MultiTermQueryConstantScoreWrapper {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl Accountable for MultiTermQueryConstantScoreWrapper {
  fn ram_bytes_used(&self) -> Result<i64> {
    self.base.ram_bytes_used()
  }
}

impl QueryBase for MultiTermQueryConstantScoreWrapper {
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
      RewritingWeight::new(query, boost, *score_mode, StandardRewritingWeight).into()
    });
    #[cfg(test)]
    let weight =
      RewritingWeight::new(self.base.query, boost, *score_mode, StandardRewritingWeight).into();
    Ok(weight)
  }
}

#[derive(Default, Clone, Copy)]
pub struct StandardRewritingWeight;

impl RewritingWeightBase for StandardRewritingWeight {
  type Iter<T>
    = OwnedDocIdSetBuilderIterator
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
    let mut builder = DocIdSetBuilder::from_terms(max_doc, terms)?;

    let mut docs: Option<TermsPosting<T>> = None;

    // Read the saved prefix using a second dictionary cursor and the saved states.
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

    // Continue with the first unsaved term, reusing the consumed postings cursor
    // where possible.
    loop {
      let reused = if let Some(cursor) = docs.as_mut() {
        terms_enum.try_reuse_postings(cursor, NONE as i32)?
      } else {
        false
      };
      if !reused {
        docs = Some(terms_enum.postings_with_flags(docs.take(), NONE as i32)?);
      }
      // A term covering every document with the field already represents the
      // entire union. Use its constant-score weight and discard the builder.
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

    Ok(WeightOrDocIdSetIterator::Iterator(iterator))
  }
}
