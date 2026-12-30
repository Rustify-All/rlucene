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
use crate::core::index::BytesRef;
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::impact::Impact;
use crate::core::index::impacts::Impacts;
use crate::core::index::impacts_enum::{ImpactsEnum, ImpactsEnumEnum2};
use crate::core::index::impacts_source::ImpactsSource;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{LRTermsEnum, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::postings_enum::FREQS;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::index::slow_impacts_enum::SlowImpactsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states;
use crate::core::index::term_states::{PrepareState, TermStates};
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query;
use crate::core::search::constant_score_scorer::{ConstantScoreDisiScorer, ConstantScoreScorer};
use crate::core::search::disi_priority_queue::DisiPriorityQueue;
use crate::core::search::disi_wrapper::DisiWrapper;
use crate::core::search::disjunction_disi_approximation::DisjunctionDISIApproximation;
use crate::core::search::disjunction_matches_iterator::from_terms_enum;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, EmptyDISI};
use crate::core::search::explanation::Explanation;
use crate::core::search::impacts_disi::SourceImpactsDISI;
use crate::core::search::index_searcher;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::matches_utils::for_field;
use crate::core::search::max_score_cache::MaxScoreCache;
use crate::core::search::query::{
  Query, QueryBase, QueryRef, QueryWeight, QueryWeightMatches, QueryWeightSs,
  QueryWeightSsBulkScorer, QueryWeightSsScorer,
};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, ScorerEnum4, TwoPhaseState};
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::scorer_types::{LeafScorerTypes, ScorerTypes};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::{SimScorer, Similarity};
use crate::core::search::term_query::TermQuery;
use crate::core::search::term_scorer::{TermScorer, TermScorerState};
use crate::core::search::term_statistics::TermStatistics;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::Weight;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::core_helper::{CoreHelper, HasIdentity};
use crate::core::util::error::UncheckedIOError;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use smallvec::SmallVec;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Matches any of several terms in one field and scores them as a single term.
/// The scorer adds the matching terms’ frequencies after multiplying each by
/// its own boost, then scores that sum once. The synthetic term statistics use
/// the largest document frequency and the sum of the total term frequencies,
/// without applying the per-term boosts.
#[derive(Clone)]
pub struct SynonymQuery {
  id: Identity,
  field: String,
  terms: Box<[TermAndBoost]>,
}

impl SynonymQuery {
  fn new(terms: Vec<TermAndBoost>, field: String) -> Self {
    Self {
      id: Identity::new(),
      field,
      terms: terms.into_boxed_slice(),
    }
  }

  /// Returns the terms in byte order, without their frequency boosts.
  pub fn get_terms(&self) -> Vec<Term> {
    self
      .terms
      .iter()
      .map(|term| Term::new(self.field.clone(), term.term.clone()))
      .collect()
  }

  /// Returns the field name of this [`SynonymQuery`].
  pub fn get_field(&self) -> &str {
    &self.field
  }

  /// Borrow each live cursor for this block only. A level is decoded only if it
  /// contributes to the requested bound.
  pub(crate) fn merge_impacts<'a, IE, I>(terms: I) -> Result<SynonymImpacts<'a, IE>>
  where
    IE: ImpactsEnum + 'a,
    I: ExactSizeIterator<Item = (&'a IE, f32)>,
  {
    let mut impacts = SmallVec::with_capacity(terms.len());
    let mut lead = 0;
    let mut lead_upto = None;
    for (i, (postings, boost)) in terms.enumerate() {
      let levels = postings.get_impacts()?;
      let upto = levels.get_doc_id_upto(0);
      // Refresh bounds as soon as any term crosses its level-zero boundary.
      if lead_upto.is_none_or(|current| upto < current) {
        lead = i;
        lead_upto = Some(upto);
      }
      impacts.push(TermImpacts {
        postings,
        levels,
        boost,
      });
    }
    Ok(SynonymImpacts { impacts, lead })
  }
}

impl PartialEq for SynonymQuery {
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field && self.terms == other.terms
  }
}

impl Eq for SynonymQuery {}

impl Hash for SynonymQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    std::any::TypeId::of::<Self>().hash(state);
    self.field.hash(state);
    self.terms.hash(state);
  }
}

impl Debug for SynonymQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self.to_string("") {
      Ok(s) => write!(f, "{}", s),
      Err(_) => Err(std::fmt::Error),
    }
  }
}

impl HasIdentity for SynonymQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl QueryBase for SynonymQuery {
  type Weight<IRC, SIM>
    = SynonymQueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, field: &str) -> Result<String> {
    let mut builder = String::from("Synonym(");
    for (i, term_and_boost) in self.terms.iter().enumerate() {
      if i != 0 {
        builder.push(' ');
      }
      builder.push_str(&TermQuery::format_term(
        &self.field,
        &term_and_boost.term,
        field,
      )?);
      if term_and_boost.boost != 1.0 {
        builder.push('^');
        builder.push_str(&format_java_float(term_and_boost.boost));
      }
    }
    builder.push(')');
    Ok(builder)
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
    if score_mode.needs_scores() {
      SynonymWeight::new(self, searcher, *score_mode, boost).map(SynonymQueryWeight::Scoring)
    } else {
      // Without scores, rewrite the synonyms as optional Boolean clauses.
      // The per-term frequency multipliers cannot affect which documents match.
      let mut builder = boolean_query::Builder::new();
      let Self {
        mut field, terms, ..
      } = self;
      if terms.len() <= index_searcher::get_max_clause_count() {
        builder.clauses.reserve_exact(terms.len());
      }
      let last = terms.len().saturating_sub(1);
      for (i, term) in terms.into_iter().enumerate() {
        let term_field = if i == last {
          std::mem::take(&mut field)
        } else {
          field.clone()
        };
        builder.add(
          TermQuery::new(Term::new(term_field, term.term)),
          Occur::Should,
        )?;
      }
      searcher
        .rewrite(builder.build())?
        .create_weight(searcher, &ScoreMode::CompleteNoScores, boost)
        .map(SynonymQueryWeight::Rewritten)
    }
  }

  fn rewrite<IRC, SIM>(&self, _searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    Self: Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Avoid building a synonym scorer for an empty query or a single unboosted term.
    if self.terms.is_empty() {
      return Ok(Some(boolean_query::Builder::new().build().into()));
    }
    if self.terms.len() == 1 && self.terms[0].boost == 1.0 {
      return Ok(Some(
        TermQuery::new(Term::new(self.field.clone(), self.terms[0].term.clone())).into(),
      ));
    }
    Ok(None)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    if !visitor.accept_field(&self.field) {
      return Ok(());
    }
    let query = self.into();
    let mut visitor = visitor.get_sub_visitor(Occur::Should, query);
    visitor.consume_terms(query, &self.get_terms())
  }
}

#[derive(Clone)]
struct TermAndBoost {
  term: BytesRef<Vec<u8>>,
  boost: f32,
}

pub(crate) struct SynonymTermBytesRefIterator<'a> {
  terms: &'a [TermAndBoost],
  index: usize,
}

impl BytesRefIterator for SynonymTermBytesRefIterator<'_> {
  type Value<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  fn next(&mut self) -> Result<Option<Self::Value<'_>>> {
    let Some(term) = self.terms.get(self.index) else {
      return Ok(None);
    };
    self.index += 1;
    Ok(Some(&term.term))
  }
}

impl PartialEq for TermAndBoost {
  fn eq(&self, other: &Self) -> bool {
    self.term == other.term && CoreHelper::compare_f32(self.boost, other.boost).is_eq()
  }
}

impl Eq for TermAndBoost {}

impl Hash for TermAndBoost {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.term.hash(state);
    (BitUtil::float_to_int_bits(self.boost) as u32).hash(state);
  }
}

pub struct SynonymWeight<
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
{
  // Explanations describe the similarity in effect when the weight was built.
  similarity: Arc<SIM>,
  // A supplier may outlive its weight. Share the immutable search inputs once
  // per supplier, and keep all leaf cursors out of this shared state.
  data: Arc<SynonymWeightData<SIM>>,
}

struct SynonymWeightData<SIM: Similarity> {
  parent_query: SynonymQuery,
  term_states: Box<[TermStates]>,
  score_mode: ScoreMode,
  // Leaf scorers can outlive both the supplier and the weight. Only the
  // similarity scorer is needed once the postings have been opened.
  sim_weight: Option<Arc<SynonymSimScorer<SIM::SimScorer>>>,
}

impl<SIM> SynonymWeight<SIM>
where
  SIM: Similarity,
{
  fn new<IRC>(
    query: SynonymQuery,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: ScoreMode,
    boost: f32,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    debug_assert!(score_mode.needs_scores());

    let collection_stats = searcher.collection_statistics(&query.field)?;
    let mut doc_freq = 0;
    let mut total_term_freq = 0;
    let mut term_states = Vec::with_capacity(query.terms.len());

    for term_and_boost in query.terms.iter() {
      let term = Term::new(query.field.clone(), term_and_boost.term.clone());
      let ts = term_states::build_with_stats(searcher, &term)?;

      let ts_doc_freq = ts.doc_freq()?;
      if ts_doc_freq > 0 {
        let term_stats = searcher.term_statistics(term, ts_doc_freq, ts.total_term_freq()?)?;
        doc_freq = doc_freq.max(term_stats.get_doc_freq());
        total_term_freq += term_stats.get_total_term_freq();
      }
      term_states.push(ts);
    }

    let similarity = searcher.get_similarity();
    let sim_weight = if doc_freq > 0 {
      let collection_stats = collection_stats.as_ref().ok_or_else(|| {
        LuceneError::illegal_state("collection statistics are missing for matching synonym terms")
      })?;
      let pseudo_stats = TermStatistics::new(
        Term::from_text(&query.field, "synonym pseudo-term"),
        doc_freq,
        total_term_freq,
      )?;
      Some(Arc::new(SynonymSimScorer(similarity.scorer(
        boost,
        collection_stats,
        &[pseudo_stats],
      )?)))
    } else {
      // No synonym occurs in the index, so no document will need a similarity score.
      None
    };

    Ok(Self {
      similarity,
      data: Arc::new(SynonymWeightData {
        parent_query: query,
        term_states: term_states.into_boxed_slice(),
        sim_weight,
        score_mode,
      }),
    })
  }
}

impl<IRC, SIM> SegmentCacheable<IRC> for SynonymWeight<SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl<IRC, SIM> Weight<IRC, SIM> for SynonymWeight<SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<crate::core::search::query::QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = &self.data.parent_query;
    if context.reader().terms(query.get_field())?.is_none() {
      return Ok(None);
    }
    for_field(&query.field, (self, context, doc).into())
  }

  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let parent_query = &self.data.parent_query;
    let Some(mut scorer) = self.scorer(context, searcher)? else {
      return Ok(Explanation::no_match_no_details("no matching term"));
    };
    if scorer.advance(doc)? != doc {
      return Ok(Explanation::no_match_no_details("no matching term"));
    }

    let freq = match &mut scorer {
      SynonymScorerEnum::A(scorer) => scorer.freq()?,
      SynonymScorerEnum::B(scorer) => scorer.freq()?,
      SynonymScorerEnum::C(scorer) => scorer.state.freq()? as f32,
      SynonymScorerEnum::D(_) => {
        return Ok(Explanation::no_match_no_details("no matching term"));
      },
    };
    let freq_explanation =
      Explanation::match_no_details(freq, format!("termFreq={}", format_java_float(freq)));

    let mut norm = 1;
    if let Some(mut norms) = context.reader().get_norm_values(&parent_query.field)?
      && norms.advance_exact(doc)?
    {
      norm = norms.long_value()?;
    }
    let sim_weight = self.data.sim_weight.as_ref().ok_or_else(|| {
      LuceneError::illegal_state("simWeight is missing for matching synonym terms")
    })?;
    let score_explanation = sim_weight.explain(freq_explanation, norm)?;
    Ok(Explanation::match_(
      score_explanation.value.clone(),
      format!(
        "weight({} in {}) [{}], result of:",
        parent_query.to_string("")?,
        doc,
        self.similarity,
      ),
      vec![score_explanation],
    ))
  }

  fn get_query(&self) -> QueryRef<'_> {
    QueryRef::Synonym(&self.data.parent_query)
  }

  type ScorerSupplier = SynonymScorerSupplier<IRCLeafReader<IRC>, SIM>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    debug_assert!(
      {
        let v = ReaderUtil::get_top_level_context(context);
        self
          .data
          .term_states
          .iter()
          .all(|term_states| term_states.was_built_for(v))
      },
      "The top-reader used to create Weight is not the same as the current reader's top-reader"
    );

    // Prepare all dictionary lookups before resolving any of them.
    let mut prepare_states = Vec::with_capacity(self.data.term_states.len());
    for term_states in &self.data.term_states {
      prepare_states.push(term_states.get(context)?);
    }
    Ok(Some(SynonymScorerSupplier {
      weight: Arc::clone(&self.data),
      prepare_states: prepare_states.into_boxed_slice(),
      iterators: None,
      cost: None,
    }))
  }

  fn count(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i32>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    <Self as Weight<IRC, SIM>>::default_count(self, context)
  }
}

/// One queue entry owns both the cursor and its frequency multiplier. The
/// disjunction advances this cursor, reads its frequency and borrows its impacts.
struct SynonymPosting<IE> {
  postings: IE,
  boost: f32,
}

impl<IE: ImpactsEnum> SynonymPosting<IE> {
  fn freq(&mut self) -> Result<f32> {
    Ok(self.boost * self.postings.freq()? as f32)
  }
}

impl<IE: ImpactsEnum> ApproximationDISI for SynonymPosting<IE> {
  fn approx_doc_id(&self) -> i32 {
    self.postings.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.postings.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.postings.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.postings.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.postings.cost()
  }
}

impl<IE: ImpactsEnum> ImpactsSource for DisjunctionDISIApproximation<SynonymPosting<IE>> {
  fn advance_shallow(&mut self, target: i32) -> Result<()> {
    for wrapper in self.all_scores_mut() {
      let postings = &mut wrapper.scorer.postings;
      if postings.doc_id() < target {
        postings.advance_shallow(target)?;
      }
    }
    Ok(())
  }

  type Impacts<'a>
    = SynonymImpacts<'a, IE>
  where
    Self: 'a;

  fn get_impacts(&self) -> Result<Self::Impacts<'_>> {
    SynonymQuery::merge_impacts(self.all_scores().iter().map(|wrapper| {
      let term = &wrapper.scorer;
      (&term.postings, term.boost)
    }))
  }
}

struct TermImpacts<'a, IE: ImpactsEnum> {
  postings: &'a IE,
  levels: IE::Impacts<'a>,
  boost: f32,
}

pub(crate) struct SynonymImpacts<'a, IE: ImpactsEnum> {
  impacts: SmallVec<TermImpacts<'a, IE>, 2>,
  lead: usize,
}

impl<IE: ImpactsEnum> SynonymImpacts<'_, IE> {
  fn merge_impacts(to_merge: SmallVec<Vec<Impact>, 8>) -> Result<Vec<Impact>> {
    let mut pq = PriorityQueue::new(to_merge.len(), SynonymSubIteratorCmp)?;
    pq.add_all_exact(to_merge.into_iter().map(SynonymSubIterator::new))?;

    let mut merged_impacts = Vec::new();

    // Sweep impacts in unsigned norm order. Each synonym contributes its last
    // frequency until a larger one replaces it. For example, the impacts (2, 10)
    // and (4, 12) can omit (2, 11), which is dominated by (2, 10). At norm 11
    // we must still count that frequency of two. Add only the changes at each
    // norm, saturate the sum at i32::MAX and emit strictly increasing bounds.
    let mut sum_tf = 0i64;
    let mut top = pq
      .top_mut()
      .ok_or_else(|| LuceneError::illegal_state("top is None"))?;
    loop {
      let norm = top.current()?.norm;
      loop {
        let current_freq = top.current()?.freq;
        sum_tf += (current_freq - top.previous_freq) as i64;
        top.next();
        top = pq.update_top()?;
        if top.current_opt().is_none() || top.current()?.norm != norm {
          break;
        }
      }

      let freq_upper_bound = std::cmp::min(i32::MAX as i64, sum_tf) as i32;
      match merged_impacts.last() {
        None => merged_impacts.push(Impact::new(freq_upper_bound, norm)),
        Some(prev_impact) => {
          debug_assert!((prev_impact.norm as u64) < (norm as u64));
          if freq_upper_bound > prev_impact.freq {
            merged_impacts.push(Impact::new(freq_upper_bound, norm));
          } // otherwise the previous impact is already more competitive
        },
      }

      if top.current_opt().is_none() {
        break;
      }
    }

    Ok(merged_impacts)
  }
}

impl<IE: ImpactsEnum> Impacts for SynonymImpacts<'_, IE> {
  fn num_levels(&self) -> usize {
    // The lead defines the levels and their boundaries for all synonyms.
    self.impacts[self.lead].levels.num_levels()
  }

  fn get_doc_id_upto(&self, level: usize) -> i32 {
    self.impacts[self.lead].levels.get_doc_id_upto(level)
  }

  fn get_impacts(&self, level: usize) -> Result<Vec<Impact>> {
    let doc_id_up_to = self.get_doc_id_upto(level);
    let mut to_merge: SmallVec<_, 8> = SmallVec::with_capacity(self.impacts.len());

    for term in &self.impacts {
      if term.postings.doc_id() > doc_id_up_to {
        continue;
      }
      let levels = &term.levels;
      let Some(impacts_level) =
        (0..levels.num_levels()).find(|&level| levels.get_doc_id_upto(level) >= doc_id_up_to)
      else {
        // No level covers this block, so use the conservative global bound.
        return Ok(vec![Impact::new(i32::MAX, 1)]);
      };
      let mut impact_list = levels.get_impacts(impacts_level)?;
      if term.boost != 1.0 {
        for impact in &mut impact_list {
          // Round up to keep an upper bound on the weighted frequency.
          impact.freq = (impact.freq as f32 * term.boost).ceil() as i32;
        }
      }
      to_merge.push(impact_list);
    }

    // At least the lead must still be positioned at or before this boundary.
    debug_assert!(!to_merge.is_empty());
    // A rare synonym may be beyond the current block, leaving only the common term.
    if to_merge.len() == 1 {
      return Ok(to_merge.remove(0));
    }

    Self::merge_impacts(to_merge)
  }
}

struct SynonymSubIterator {
  iterator: Vec<Impact>,
  current: Option<usize>,
  previous_freq: i32,
}

impl SynonymSubIterator {
  fn new(impacts: Vec<Impact>) -> Self {
    let current = if impacts.is_empty() { None } else { Some(0) };
    Self {
      iterator: impacts,
      current,
      previous_freq: 0,
    }
  }

  fn next(&mut self) {
    let Some(idx) = self.current else {
      return;
    };
    self.previous_freq = self.iterator[idx].freq;
    let next_idx = idx + 1;
    self.current = if next_idx >= self.iterator.len() {
      None
    } else {
      Some(next_idx)
    };
  }

  fn current(&self) -> Result<&Impact> {
    self
      .current_opt()
      .ok_or_else(|| LuceneError::illegal_state("current is None"))
  }

  fn current_opt(&self) -> Option<&Impact> {
    self.current.map(|idx| &self.iterator[idx])
  }
}

struct SynonymSubIteratorCmp;

impl Compare<SynonymSubIterator> for SynonymSubIteratorCmp {
  fn less_than(&self, a: &SynonymSubIterator, b: &SynonymSubIterator) -> Result<bool> {
    // An exhausted iterator has no current impact and sorts after all remaining norms.
    match (a.current_opt(), b.current_opt()) {
      (None, _) => Ok(false),
      (_, None) => Ok(true),
      (Some(a), Some(b)) => Ok((a.norm as u64) < (b.norm as u64)),
    }
  }
}

type SynonymImpactsEnum<ST> =
  ImpactsEnumEnum2<<ST as ScorerTypes>::Impacts, SlowImpactsEnum<<ST as ScorerTypes>::Posting>>;

/// Keeps synonym scorers distinct from ordinary term scorers at the shared
/// scorer boundary even when a custom similarity returns an enum scorer.
pub struct SynonymSimScorer<SS>(SS);

impl<SS: SimScorer> SimScorer for SynonymSimScorer<SS> {
  fn score(&self, freq: f32, norm: i64) -> f32 {
    self.0.score(freq, norm)
  }

  fn explain(&self, freq: Explanation, norm: i64) -> Result<Explanation> {
    self.0.explain(freq, norm)
  }
}

pub(crate) type SynonymTermScorer<
  ST,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = TermScorer<
  crate::core::search::term_scorer::PostingsTermState<
    SynonymImpactsEnum<ST>,
    Arc<SynonymSimScorer<<SIM as Similarity>::SimScorer>>,
  >,
  <ST as ScorerTypes>::Norm,
>;

type SynonymImpactsDISI<ST, SIM> = SourceImpactsDISI<
  DisjunctionDISIApproximation<SynonymPosting<SynonymImpactsEnum<ST>>>,
  Arc<SynonymSimScorer<<SIM as Similarity>::SimScorer>>,
>;

type EmptySynonymScorer = ConstantScoreDisiScorer<EmptyDISI>;

#[doc(hidden)]
pub struct SynonymScorer<
  ST,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  impacts_disi: SynonymImpactsDISI<ST, SIM>,
  norms: Option<<ST as ScorerTypes>::Norm>,
  score_mode: ScoreMode,
}

impl<ST, SIM> SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn new(
    impacts_disi: SynonymImpactsDISI<ST, SIM>,
    norms: Option<<ST as ScorerTypes>::Norm>,
    score_mode: ScoreMode,
  ) -> Self {
    Self {
      impacts_disi,
      norms,
      score_mode,
    }
  }

  fn freq(&mut self) -> Result<f32> {
    let disjunction = self.impacts_disi.iterator_mut();
    let list_index = disjunction.top_list_root();
    let all_scores = disjunction.all_scores_mut();
    let mut freq = all_scores[list_index].scorer.freq()?;
    let mut next = all_scores[list_index].next;
    while let Some(next_index) = next {
      freq += all_scores[next_index].scorer.freq()?;
      next = all_scores[next_index].next;
    }
    Ok(freq)
  }

  fn use_impacts_disi(&self) -> bool {
    self.score_mode == ScoreMode::TopScores
  }
}

impl<ST, SIM> FixedScore for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
}

impl<ST, SIM> Scorable for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    let mut norm = 1;
    let doc = self.doc_id();
    if let Some(ref mut norms) = self.norms
      && norms.advance_exact(doc)?
    {
      norm = norms.long_value()?;
    }
    let freq = self.freq()?;
    Ok(self.impacts_disi.max_score_cache().scorer.score(freq, norm))
  }

  fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
    self.impacts_disi.set_min_competitive_score(min_score);
    Ok(())
  }

  fn cost(&self) -> Result<i64> {
    self.impacts_disi.cost()
  }
}

impl<ST, SIM> DocIdSetIterator for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn doc_id(&self) -> i32 {
    self.impacts_disi.doc_id()
  }
  fn next_doc(&mut self) -> Result<i32> {
    if self.use_impacts_disi() {
      DocIdSetIterator::next_doc(&mut self.impacts_disi)
    } else {
      DocIdSetIterator::next_doc(self.impacts_disi.iterator_mut())
    }
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    if self.use_impacts_disi() {
      DocIdSetIterator::advance(&mut self.impacts_disi, target)
    } else {
      DocIdSetIterator::advance(self.impacts_disi.iterator_mut(), target)
    }
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    if self.use_impacts_disi() {
      DocIdSetIterator::slow_advance(&mut self.impacts_disi, target)
    } else {
      DocIdSetIterator::slow_advance(self.impacts_disi.iterator_mut(), target)
    }
  }
  fn cost(&self) -> Result<i64> {
    self.impacts_disi.cost()
  }
}
impl<ST, SIM> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
}
impl<ST, SIM> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
}
impl<ST, SIM> ApproximationDISI for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn approx_doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(self)
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(self)
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(self, target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(self, target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}
impl<ST, SIM> ApproximationBitSetAccess for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn approx_is_bit_iter(&self) -> bool {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::is_bit_iter(self)
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::get(self, index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::set_doc_id(self, doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::bit_set_length(self)
  }
}

impl<ST, SIM> TwoPhaseIterator for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl<ST, SIM> Scorer for SynonymScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.doc_id())
  }

  fn advance_shallow(&mut self, target: i32) -> Result<i32> {
    self
      .impacts_disi
      .max_score_cache_mut()
      .advance_shallow(target)
  }

  fn get_max_score(&mut self, upto: i32) -> Result<f32> {
    self.impacts_disi.max_score_cache_mut().get_max_score(upto)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}

#[doc(hidden)]
pub struct FreqBoostTermScorer<
  ST,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  boost: f32,
  in_: SynonymTermScorer<ST, SIM>,
  norms: Option<<ST as ScorerTypes>::Norm>,
}

impl<ST, SIM> FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn new(
    boost: f32,
    in_: SynonymTermScorer<ST, SIM>,
    norms: Option<<ST as ScorerTypes>::Norm>,
  ) -> Result<Self> {
    if boost.is_nan()
      || CoreHelper::compare_f32(boost, 0.0).is_lt()
      || CoreHelper::compare_f32(boost, 1.0).is_gt()
    {
      return Err(LuceneError::illegal_argument(
        "boost must be a positive float between 0 (exclusive) and 1 (inclusive)",
      ));
    }
    Ok(Self { boost, in_, norms })
  }

  fn freq(&mut self) -> Result<f32> {
    Ok(self.boost * self.in_.state.freq()? as f32)
  }
}

impl<ST, SIM> FixedScore for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
}

impl<ST, SIM> Scorable for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    let mut norm = 1;
    let doc = (self.in_).scoring_doc_id()?;
    if let Some(ref mut norms) = self.norms
      && norms.advance_exact(doc)?
    {
      norm = norms.long_value()?;
    }
    let freq = self.freq()?;
    Ok(self.in_.state.sim_scorer().score(freq, norm))
  }

  fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
    self.in_.set_min_competitive_score(min_score)
  }
}

impl<ST, SIM> DocIdSetIterator for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&self.in_)
  }
  fn next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut self.in_)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut self.in_, target)
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut self.in_, target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.in_)
  }
}
impl<ST, SIM> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn get_fixed_bit_set(&self) -> Option<&crate::core::util::fixed_bit_set::FixedBitSet> {
    let iterator = { &self.in_ };
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_fixed_bit_set(
      iterator,
    )
  }
  fn get_sparse_fixed_bit_set(
    &self,
  ) -> Option<&crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet> {
    let iterator = { &self.in_ };
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_sparse_fixed_bit_set(
      iterator,
    )
  }
  fn get_doc_base_fixed_bit_set(
    &self,
  ) -> Option<(usize, &crate::core::util::fixed_bit_set::FixedBitSet)> {
    let iterator = { &self.in_ };
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_doc_base_fixed_bit_set(
      iterator,
    )
  }
}
impl<ST, SIM> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn is_bit_iter(&self) -> bool {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::is_bit_iter(&self.in_)
  }
  fn get(&self, index: usize) -> Result<bool> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::get(&self.in_, index)
  }
  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::set_doc_id(&mut self.in_, doc)
  }
  fn bit_set_length(&self) -> Result<usize> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::bit_set_length(&self.in_)
  }
}
impl<ST, SIM> ApproximationDISI for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn approx_doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(self)
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(self)
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(self, target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(self, target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}
impl<ST, SIM> ApproximationBitSetAccess for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn approx_is_bit_iter(&self) -> bool {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::is_bit_iter(self)
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::get(self, index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::set_doc_id(self, doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::bit_set_length(self)
  }
}

impl<ST, SIM> TwoPhaseIterator for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl<ST, SIM> Scorer for FreqBoostTermScorer<ST, SIM>
where
  SIM: Similarity,
  ST: ScorerTypes + 'static,
{
  fn scoring_doc_id(&mut self) -> Result<i32> {
    (self.in_).scoring_doc_id()
  }

  fn advance_shallow(&mut self, target: i32) -> Result<i32> {
    self.in_.advance_shallow(target)
  }

  fn get_max_score(&mut self, upto: i32) -> Result<f32> {
    self.in_.get_max_score(upto)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}

type SynonymScorerEnum<
  ST,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = ScorerEnum4<
  SynonymScorer<ST, SIM>,
  FreqBoostTermScorer<ST, SIM>,
  SynonymTermScorer<ST, SIM>,
  EmptySynonymScorer,
>;

type LeafSynonymPosting<LR, SIM> = SynonymPosting<SynonymImpactsEnum<LeafScorerTypes<LR, SIM>>>;

pub struct SynonymScorerSupplier<
  LR,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
  LR: LeafReader + 'static,
{
  weight: Arc<SynonymWeightData<SIM>>,
  prepare_states: Box<[Option<PrepareState<LRTermsEnum<LR>>>]>,
  iterators: Option<Vec<LeafSynonymPosting<LR, SIM>>>,
  // Remains available after get() moves the cursors into the scorer.
  cost: Option<i64>,
}

impl<LR, SIM> SynonymScorerSupplier<LR, SIM>
where
  SIM: Similarity,
  LR: LeafReader + 'static,
{
  fn init(&mut self, context: &LeafReaderContext<LR>) -> Result<i64> {
    if let Some(cost) = self.cost {
      return Ok(cost);
    }

    let query = &self.weight.parent_query;
    let mut iterators = Vec::with_capacity(query.terms.len());
    for ((term, states), prepared) in query
      .terms
      .iter()
      .zip(&self.weight.term_states)
      .zip(&mut self.prepare_states)
    {
      let Some(prepared) = prepared else {
        continue;
      };
      let Some(state) = states.resolve(prepared)? else {
        continue;
      };
      let mut terms_enum = context
        .reader()
        .terms(&query.field)?
        .ok_or_else(|| LuceneError::illegal_state("term should exist here"))?
        .iterator()?;
      terms_enum.seek_exact_with_state(&term.term, state.as_ref())?;
      let postings = if self.weight.score_mode == ScoreMode::TopScores {
        let cursor = terms_enum.impacts(FREQS as i32)?;
        #[cfg(test)]
        let cursor =
          crate::test_framework::core::search::erased_impacts::ErasedScoringImpacts::new(cursor);
        ImpactsEnumEnum2::A(cursor)
      } else {
        ImpactsEnumEnum2::B(SlowImpactsEnum::new(
          terms_enum.postings_with_flags(None, FREQS as i32)?,
        ))
      };
      iterators.push(SynonymPosting {
        postings,
        boost: term.boost,
      });
    }

    let mut cost = 0;
    for term in &iterators {
      cost += term.postings.cost()?;
    }

    self.prepare_states = Box::default();
    self.iterators = Some(iterators);
    self.cost = Some(cost);
    Ok(cost)
  }

  fn get_scorer(
    &mut self,
    context: &LeafReaderContext<LR>,
  ) -> Result<SynonymScorerEnum<LeafScorerTypes<LR, SIM>, SIM>> {
    self.init(context)?;
    let Some(iterators) = self.iterators.take() else {
      return Err(LuceneError::illegal_state(
        "ScorerSupplier.get must be called at most once",
      ));
    };

    let score_mode = self.weight.score_mode;
    if iterators.is_empty() {
      return Ok(SynonymScorerEnum::D(ConstantScoreScorer::from_disi(
        0.0,
        score_mode,
        EmptyDISI::new(),
      )));
    }

    let sim_weight = self.weight.sim_weight.clone().ok_or_else(|| {
      LuceneError::illegal_state("simWeight is missing for matching synonym terms")
    })?;
    let norms = context
      .reader()
      .get_norm_values(self.weight.parent_query.get_field())?;

    // Some synonyms may be absent from this leaf. A disjunction needs at least two iterators.
    let mut iterators = iterators.into_iter();
    if iterators.len() == 1 {
      let SynonymPosting { postings, boost } =
        expect_invariant!(iterators.next(), "one synonym remains");
      return if boost == 1.0 {
        let scorer = TermScorer::from_postings(postings, sim_weight, norms);
        Ok(SynonymScorerEnum::C(scorer))
      } else {
        let scorer = TermScorer::from_postings(postings, sim_weight, None);
        Ok(SynonymScorerEnum::B(FreqBoostTermScorer::new(
          boost, scorer, norms,
        )?))
      };
    }

    // The child TermScorers supply the cursor and cost only. Borrow the similarity
    // during construction and keep it and the norms once on the disjunction.
    let mut wrappers = Vec::with_capacity(iterators.len());
    let mut queue = DisiPriorityQueue::new(iterators.len());
    for (idx, SynonymPosting { postings, boost }) in iterators.enumerate() {
      let scorer = TermScorer::from_postings(
        postings,
        sim_weight.as_ref(),
        None::<LR::NormNumericDocValues>,
      );
      wrappers.push(DisiWrapper::from_scorer(scorer, |scorer| SynonymPosting {
        postings: scorer.into_postings(),
        boost,
      })?);
      queue.add(idx, &wrappers);
    }

    // No child has a second phase. The exact disjunction also supplies the
    // impacts for the very same cursors, as in ExactPhraseMatcher.
    let iterator = DisjunctionDISIApproximation::new(queue, wrappers)?;
    let max_score_cache = MaxScoreCache::new(iterator, sim_weight);
    let impacts_disi = SourceImpactsDISI::from_source(max_score_cache);
    Ok(SynonymScorerEnum::A(SynonymScorer::new(
      impacts_disi,
      norms,
      score_mode,
    )))
  }
}

impl<IRC, SIM> ScorerSupplier<IRC, SIM> for SynonymScorerSupplier<IRCLeafReader<IRC>, SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  type Scorer = SynonymScorerEnum<LeafScorerTypes<IRCLeafReader<IRC>, SIM>, SIM>;
  type BulkScorer = crate::core::search::weight::DefaultBulkScorer<Self::Scorer>;

  fn get(
    &mut self,
    _lead_cost: i64,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.get_scorer(context)
  }

  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(Some(self.default_bulk_scorer(context, searcher)?))
  }

  fn cost(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.init(context).map_err(|error| {
      let mut err = UncheckedIOError::new("");
      err.add_suppressed(error);
      err.into()
    })
  }
}

/// A builder for [`SynonymQuery`].
pub struct Builder {
  field: String,
  terms: Vec<TermAndBoost>,
}

impl Builder {
  /// Starts an empty synonym query for `field`.
  pub fn new<T>(field: T) -> Self
  where
    T: Into<String>,
  {
    Self {
      field: field.into(),
      terms: Vec::new(),
    }
  }

  /// Adds a term from the builder’s field with frequency multiplier one.
  pub fn add_term<TermInput>(&mut self, term: TermInput) -> Result<&mut Self>
  where
    TermInput: Into<Term>,
  {
    self.add_term_with_boost(term, 1.0)
  }

  /// Adds a term from the builder’s field. The multiplier `0 < boost <= 1` scales
  /// its frequency within a document when scoring.
  pub fn add_term_with_boost<TermInput>(&mut self, term: TermInput, boost: f32) -> Result<&mut Self>
  where
    TermInput: Into<Term>,
  {
    let term = term.into();
    if self.field != term.field {
      return Err(LuceneError::illegal_argument(
        "Synonyms must be across the same field",
      ));
    }
    self.add_bytes_with_boost(term.bytes, boost)
  }

  /// Adds text, owned or borrowed bytes, or a `BytesRef` for this field.
  /// The multiplier scales this term’s contribution to the matching document’s
  /// frequency. Rejects NaN, values outside `(0, 1]` and additions beyond the
  /// searcher’s clause limit.
  pub fn add_bytes_with_boost<B>(&mut self, term: B, boost: f32) -> Result<&mut Self>
  where
    B: Into<BytesRef<Vec<u8>>>,
  {
    if boost.is_nan() || boost <= 0.0 || boost > 1.0 {
      return Err(LuceneError::illegal_argument(
        "boost must be a positive float between 0 (exclusive) and 1 (inclusive)",
      ));
    }
    if self.terms.len() >= index_searcher::get_max_clause_count() {
      return Err(index_searcher::new_nested());
    }
    self.terms.push(TermAndBoost {
      term: term.into(),
      boost,
    });
    Ok(self)
  }

  /// Sorts entries by term bytes and builds the query, keeping duplicate entries.
  pub fn build(mut self) -> SynonymQuery {
    self.terms.sort_by(|a, b| a.term.cmp(&b.term));
    SynonymQuery::new(self.terms, self.field)
  }
}

impl crate::core::util::accountable::Accountable for SynonymQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

impl<SIM> SynonymWeight<SIM>
where
  SIM: Similarity,
{
  pub(crate) fn matches_iterator<'a, IRC: IndexReaderContext + 'static>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
  ) -> Result<
    Option<crate::core::search::query::QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>>,
  > {
    let query = &self.data.parent_query;
    let field = query.get_field();
    // MatchesIterator::get_query returns an owned query handle. All matches
    // from this iterator share that one snapshot.
    from_terms_enum(
      context,
      doc,
      Arc::new(query.clone().into()),
      field,
      SynonymTermBytesRefIterator {
        terms: &query.terms,
        index: 0,
      },
    )
    .map(|value| value.map(|iterator| Box::new(iterator).into()))
  }
}

/// Uses a synonym weight when scores are needed and the rewritten disjunction’s
/// weight otherwise.
pub enum SynonymQueryWeight<
  IRC: IndexReaderContext + 'static,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
{
  Scoring(SynonymWeight<SIM>),
  Rewritten(QueryWeight<IRC, SIM>),
}
impl<IRC: IndexReaderContext + 'static, SIM> SegmentCacheable<IRC> for SynonymQueryWeight<IRC, SIM>
where
  SIM: Similarity,
{
  fn is_cacheable(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    match self {
      Self::Scoring(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
      Self::Rewritten(inner) => SegmentCacheable::<IRC>::is_cacheable(inner, context),
    }
  }
}
impl<IRC: IndexReaderContext + 'static, SIM> Weight<IRC, SIM> for SynonymQueryWeight<IRC, SIM>
where
  SIM: Similarity,
{
  type ScorerSupplier = QueryWeightSs<IRC, SIM>;
  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::matches(inner, context, doc, searcher),
    }
  }
  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::explain(inner, context, doc, searcher),
    }
  }
  fn get_query(&self) -> QueryRef<'_> {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::get_query(inner),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::get_query(inner),
    }
  }
  fn scorer(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightSsScorer<IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsScorer::<IRC, SIM>::new)),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::scorer(inner, context, searcher),
    }
  }
  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher)
        .map(|supplier| supplier.map(Into::into)),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::scorer_supplier(inner, context, searcher),
    }
  }
  fn bulk_scorer(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightSsBulkScorer<IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher)
        .map(|scorer| scorer.map(QueryWeightSsBulkScorer::<IRC, SIM>::new)),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::bulk_scorer(inner, context, searcher),
    }
  }
  fn count(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i32>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::count(inner, context, searcher),
    }
  }
  fn default_count(&self, context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<i32> {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::default_count(inner, context),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::default_count(inner, context),
    }
  }
  fn is_cache_wrapper(&self) -> bool {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::is_cache_wrapper(inner),
    }
  }
  fn into_inner_weight(self: Box<Self>) -> Option<QueryWeight<IRC, SIM>> {
    match *self {
      Self::Scoring(_) => None,
      Self::Rewritten(inner) => inner.into_inner_weight(),
    }
  }
  #[cfg(test)]
  fn as_any(&mut self) -> &mut dyn std::any::Any {
    match self {
      Self::Scoring(inner) => Weight::<IRC, SIM>::as_any(inner),
      Self::Rewritten(inner) => Weight::<IRC, SIM>::as_any(inner),
    }
  }
}
impl<IRC: IndexReaderContext + 'static, SIM> From<SynonymQueryWeight<IRC, SIM>>
  for QueryWeight<IRC, SIM>
where
  SIM: Similarity,
{
  fn from(value: SynonymQueryWeight<IRC, SIM>) -> Self {
    match value {
      SynonymQueryWeight::Scoring(inner) => inner.into(),
      SynonymQueryWeight::Rewritten(inner) => inner,
    }
  }
}
