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
use crate::core::document::feature_field::FeatureFunction;
use crate::core::index::BytesRef;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::{FREQS, PostingsEnum};
use crate::core::index::term::Term;
use crate::core::index::terms::{Terms, TermsTE, TermsWithEmpty, get_terms};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeight, QueryWeightSsScorer};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::search::term_scorer::TermScorer;
use crate::core::search::weight::{DefaultBulkScorer, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone)]
pub struct FeatureQuery {
  field_name: Arc<str>,
  feature_name: Arc<str>,
  function: Arc<FeatureFunction>,
  id: Identity,
}

impl FeatureQuery {
  pub(crate) fn new(field_name: &str, feature_name: &str, function: FeatureFunction) -> Self {
    Self {
      field_name: field_name.into(),
      feature_name: feature_name.into(),
      function: Arc::new(function),
      id: Identity::new(),
    }
  }
}

impl PartialEq for FeatureQuery {
  fn eq(&self, other: &Self) -> bool {
    self.field_name == other.field_name
      && self.feature_name == other.feature_name
      && self.function == other.function
  }
}

impl Eq for FeatureQuery {}

impl Hash for FeatureQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field_name.hash(state);
    self.feature_name.hash(state);
    self.function.hash(state);
  }
}

impl QueryBase for FeatureQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = QueryWeight<IRC, SIM>;

  fn rewrite<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let rewritten = self.function.rewrite(searcher)?;
    Ok(rewritten.map(|function| Self::new(&self.field_name, &self.feature_name, function).into()))
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if !score_mode.needs_scores() {
      // We don't need scores (e.g. for faceting). Since features are stored as terms,
      // allow TermQuery to optimize this case.
      let tq = TermQuery::new(Term::from_text(
        self.field_name.as_ref(),
        self.feature_name.as_ref(),
      ));
      return searcher
        .rewrite(tq)?
        .create_weight(searcher, score_mode, boost);
    }
    Ok(FeatureWeight { query: self, boost }.into())
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(&self.field_name) {
      visitor.visit_leaf(self.into())?;
    }
    Ok(())
  }

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "FeatureQuery(field={}, feature={}, function={})",
      self.field_name, self.feature_name, self.function
    ))
  }
}

impl fmt::Debug for FeatureQuery {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

impl HasIdentity for FeatureQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for FeatureQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

pub(crate) struct FeatureWeight {
  query: FeatureQuery,
  boost: f32,
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for FeatureWeight {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM> for FeatureWeight {
  type ScorerSupplier = FeatureScorerSupplier<IRCLeafReader<IRC>>;

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    let FeatureQuery {
      field_name,
      feature_name,
      function,
      ..
    } = &self.query;
    let desc = format!(
      "weight({} in {doc}) [{function}]",
      self.query.to_string("")?
    );
    let Some(terms) = context.reader().terms(field_name)? else {
      return Ok(Explanation::no_match_no_details(format!(
        "{desc}. Field {field_name} doesn't exist."
      )));
    };
    let mut terms_enum = terms.iterator()?;
    if !terms_enum.seek_exact(&BytesRef::<Vec<u8>>::from_string(feature_name))? {
      return Ok(Explanation::no_match_no_details(format!(
        "{desc}. Feature {feature_name} doesn't exist."
      )));
    }
    let mut postings = terms_enum.postings_with_flags(None, i32::from(FREQS))?;
    if postings.advance(doc)? != doc {
      return Ok(Explanation::no_match_no_details(format!(
        "{desc}. Feature {feature_name} isn't set."
      )));
    }
    function.explain(field_name, feature_name, self.boost, postings.freq()?)
  }

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>> {
    let terms = get_terms(context.reader(), &self.query.field_name)?;
    let mut terms_enum = terms.iterator()?;
    if !terms_enum.seek_exact(&BytesRef::<Vec<u8>>::from_string(&self.query.feature_name))? {
      return Ok(None);
    }
    let doc_freq = terms_enum.doc_freq()?;
    Ok(Some(FeatureScorerSupplier {
      terms_enum,
      doc_freq,
      function: self.query.function.clone(),
      boost: self.boost,
      top_level_scoring_clause: false,
    }))
  }
}

pub(crate) struct FeatureScorerSupplier<LR: LeafReader> {
  terms_enum: TermsTE<TermsWithEmpty<LR::Terms>>,
  doc_freq: i32,
  function: Arc<FeatureFunction>,
  boost: f32,
  top_level_scoring_clause: bool,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> ScorerSupplier<IRC, SIM>
  for FeatureScorerSupplier<IRCLeafReader<IRC>>
{
  type Scorer = QueryWeightSsScorer<IRC, SIM>;
  type BulkScorer = DefaultBulkScorer<Self::Scorer>;

  fn get(
    &mut self,
    _lead_cost: i64,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer> {
    // Select the concrete SimScorer once, before iterating the postings.
    macro_rules! term_scorer {
      ($scorer:expr) => {{
        let scorer = $scorer;
        let impacts = self.terms_enum.impacts(i32::from(FREQS))?;
        #[cfg(test)]
        let impacts =
          crate::test_framework::core::search::erased_impacts::ErasedScoringImpacts::new(impacts);
        Self::Scorer::new(TermScorer::from_impacts(
          impacts,
          scorer,
          None,
          self.top_level_scoring_clause,
        ))
      }};
    }
    Ok(match self.function.as_ref() {
      FeatureFunction::Linear(f) => term_scorer!(f.scorer(self.boost)),
      FeatureFunction::Log(f) => term_scorer!(f.scorer(self.boost)),
      FeatureFunction::Saturation(f) => term_scorer!(f.scorer(self.boost)?),
      FeatureFunction::Sigmoid(f) => term_scorer!(f.scorer(self.boost)),
    })
  }

  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.default_bulk_scorer(context, searcher).map(Some)
  }

  fn cost(
    &mut self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64> {
    Ok(i64::from(self.doc_freq))
  }

  fn set_top_level_scoring_clause(&mut self) -> Result<()> {
    self.top_level_scoring_clause = true;
    Ok(())
  }
}
