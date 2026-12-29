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

use crate::core::codecs::block_term_state::TermStateEnum;
use crate::core::index::bytes_ref::{BytesRef, BytesRefValue};
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::{ALL, POSITIONS};
use crate::core::index::slow_impacts_enum::SlowImpactsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_states::build_with_stats;
use crate::core::index::terms::{Terms, get_terms};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::constant_score_scorer::ConstantScoreDisiScorer;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::doc_id_set_iterator::EmptyDISI;
use crate::core::search::exact_phrase_matcher::ExactPhraseMatcher;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::multi_phrase_query::{
  MultiPhrasePostingsEnum, UnionFullPostingsEnum, UnionPostingsEnum,
};
use crate::core::search::multi_term_query::{
  MultiTermQuery, MultiTermQuerySet, dispatch_multi_term_query,
};
use crate::core::search::phrase_matcher::PhraseMatcherEnum;
use crate::core::search::phrase_query::{PostingsAndFreq, term_positions_cost};
use crate::core::search::phrase_weight::{
  PhraseMatcherResult, PhraseWeight, PhraseWeightBase, PhraseWeightMeta, SimScorerImpl,
  SimScorerType,
};
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sloppy_phrase_matcher::SloppyPhraseMatcher;
use crate::core::search::term_query::TermQuery;
use crate::core::search::term_statistics::TermStatistics;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::accountable::Accountable;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
#[cfg(test)]
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::{Debug, Formatter, Write};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A generalized [phrase query](crate::core::search::phrase_query::PhraseQuery)
/// in which a position can match any expansion of a [MultiTermQuery].
///
/// Build this immutable query with [Builder]. Like a
/// [MultiPhraseQuery](crate::core::search::multi_phrase_query::MultiPhraseQuery),
/// it allows alternatives at each position. It computes the alternatives at
/// search time using one expansion budget shared by all multi-term queries and
/// segments.
///
/// This is equivalent to an ordered
/// [SpanNearQuery](crate::queries::span::span_near_query::SpanNearQuery)
/// composed of [SpanTermQuery](crate::queries::span::span_term_query::SpanTermQuery)
/// and [SpanMultiTermQueryWrapper](crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper)
/// clauses. It resolves single terms first, then expands the multi-terms in
/// phrase order. A term with no match stops the query immediately. Segments
/// where a term is absent can be skipped when expanding later terms. This can
/// eliminate later expansions on some or even all segments.
///
/// This API is experimental.
#[derive(Clone)]
pub struct PhraseWildcardQuery {
  id: Identity,
  field: Arc<str>,
  phrase_terms: Arc<[PhraseTerm]>,
  slop: i32,
  max_multi_term_expansions: i32,
  segment_optimization_enabled: bool,
}

impl PhraseWildcardQuery {
  fn new(
    field: Arc<str>,
    phrase_terms: Arc<[PhraseTerm]>,
    slop: i32,
    max_multi_term_expansions: i32,
    segment_optimization_enabled: bool,
  ) -> Self {
    Self {
      id: Identity::new(),
      field,
      phrase_terms,
      slop,
      max_multi_term_expansions,
      segment_optimization_enabled,
    }
  }

  pub fn get_field(&self) -> &str {
    &self.field
  }
}

impl QueryBase for PhraseWildcardQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn rewrite<IRC, SIM>(&self, _searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(match self.phrase_terms.as_ref() {
      [] => Some(MatchNoDocsQuery::with_reason("Empty PhraseWildcardQuery").into()),
      [term] => Some(term.get_query()),
      _ => None,
    })
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if !visitor.accept_field(&self.field) {
      return Ok(());
    }
    let mut visitor = visitor.get_sub_visitor(Occur::Must, self.into());
    for phrase_term in self.phrase_terms.iter() {
      match phrase_term {
        PhraseTerm::Single(term) => TermQuery::new(term.clone()).visit(&mut visitor)?,
        // The existing multi-term query can be visited through a borrow.
        PhraseTerm::Multi(query) => query.visit(&mut visitor)?,
      }
    }
    Ok(())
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
  {
    // Visit segments in ascending order of term count. Smaller segments generally
    // contain the newest documents. If a phrase term has no match in a segment,
    // collection can remove that segment and avoid expanding later terms there.
    // The expansion limit covers all multi-terms and segments. Starting with the
    // smallest segments makes it more likely that later terms can use spare capacity.
    let mut segments = SegmentTermsSizeComparator { field: &self.field }
      .create_terms_size_sorted_copy_of(searcher.get_top_reader_context().leaves()?)?;

    // Both passes record term states and statistics for every phrase position.
    let mut terms_data = self.create_terms_data(segments.len());

    // Collect the single terms first and stop as soon as one has no matches.
    let mut num_multi_terms = 0;
    for (position, phrase_term) in self.phrase_terms.iter().enumerate() {
      match phrase_term {
        PhraseTerm::Multi(_) => num_multi_terms += 1,
        PhraseTerm::Single(term) => {
          #[cfg(test)]
          TestCounters::inc_single_term_analysis_count();
          if self.collect_single_term_data(
            term,
            searcher,
            &mut segments,
            position,
            &mut terms_data,
          )? == 0
          {
            // A single term that matches no segment rules out the whole phrase.
            return Ok(self.early_stop_weight().into());
          }
        },
      }
    }

    // Expand multi-terms only as needed, stopping if one matches no segment.
    let mut remaining_expansions = self.max_multi_term_expansions;
    let mut remaining_multi_terms = num_multi_terms;
    for (position, phrase_term) in self.phrase_terms.iter().enumerate() {
      if let PhraseTerm::Multi(query) = phrase_term {
        #[cfg(test)]
        TestCounters::inc_multi_term_analysis_count();
        debug_assert!(
          remaining_expansions >= 0 && remaining_expansions <= self.max_multi_term_expansions
        );
        debug_assert!(remaining_multi_terms > 0);
        // Divide the remaining expansion budget evenly among the unprocessed multi-terms,
        // including this one. A custom expansion strategy could use this count directly.
        let max_expansions_for_term = remaining_expansions / remaining_multi_terms;
        let num_expansions = self.collect_multi_term_data(
          query,
          searcher,
          &mut segments,
          position,
          max_expansions_for_term,
          &mut terms_data,
        )?;
        debug_assert!(num_expansions >= 0 && num_expansions <= max_expansions_for_term);
        if num_expansions == 0 {
          // This multi-term matched no segment, so the entire phrase fails.
          return Ok(self.early_stop_weight().into());
        }
        // Unused expansions remain available to subsequent multi-terms.
        remaining_expansions -= num_expansions;
        remaining_multi_terms -= 1;
      }
    }
    debug_assert_eq!(remaining_multi_terms, 0);
    debug_assert!(remaining_expansions >= 0);

    // TestCounters::get().print_test_counters(&terms_data);

    if terms_data.are_all_terms_matching() {
      self
        .create_phrase_weight(searcher, score_mode, boost, terms_data)
        .map(Into::into)
    } else {
      Ok(self.no_match_weight().into())
    }
  }

  fn to_string(&self, omitted_field: &str) -> Result<String> {
    let mut buffer = String::from("phraseWildcard(");
    if self.field.as_ref() != omitted_field {
      write!(buffer, "{}:", self.field)?;
    }
    buffer.push('"');
    for (index, phrase_term) in self.phrase_terms.iter().enumerate() {
      if index != 0 {
        buffer.push(' ');
      }
      phrase_term.write_to(&mut buffer)?;
    }
    buffer.push('"');
    if self.slop != 0 {
      write!(buffer, "~{}", self.slop)?;
    }
    buffer.push(')');
    Ok(buffer)
  }
}

impl PhraseWildcardQuery {
  /// Allocates the per-position collection data for this phrase.
  fn create_terms_data(&self, num_segments: usize) -> TermsData {
    TermsData::new(self.phrase_terms.len(), num_segments)
  }

  fn early_stop_weight(self) -> PhraseWildcardNoMatchWeight {
    #[cfg(test)]
    TestCounters::inc_query_early_stop_count();
    self.no_match_weight()
  }

  fn no_match_weight(self) -> PhraseWildcardNoMatchWeight {
    PhraseWildcardNoMatchWeight { query: self }
  }
}

/// Weight used when no segment can match the phrase.
pub(crate) struct PhraseWildcardNoMatchWeight {
  query: PhraseWildcardQuery,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for PhraseWildcardNoMatchWeight
{
  type ScorerSupplier = DefaultScorerSupplier<ConstantScoreDisiScorer<EmptyDISI>>;

  fn scorer_supplier(
    &self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>> {
    Ok(None)
  }

  fn explain(
    &self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    ConstantScoreWeight::new(0.0).explain::<ConstantScoreDisiScorer<EmptyDISI>, _>(
      None,
      doc,
      self.query.to_string("")?,
    )
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

impl<IRC: IndexReaderContext + 'static> SegmentCacheable<IRC> for PhraseWildcardNoMatchWeight {
  fn is_cacheable(&self, _context: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl PhraseWildcardQuery {
  fn create_phrase_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
    terms_data: TermsData,
  ) -> Result<PhraseWeight<PhraseWildcardQueryWeightBase<SIM>, SIM>>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let base = PhraseWeightMeta::new(
      self.field.to_string(),
      *score_mode,
      searcher.get_similarity(),
    );
    PhraseWeight::new(
      searcher,
      PhraseWildcardQueryWeightBase {
        query: self,
        boost,
        base,
        terms_data,
      },
    )
  }
}

pub struct PhraseWildcardQueryWeightBase<SIM: Similarity> {
  query: PhraseWildcardQuery,
  boost: f32,
  base: PhraseWeightMeta<SIM>,
  terms_data: TermsData,
}

impl<SIM: Similarity> PhraseWeightBase<SIM> for PhraseWildcardQueryWeightBase<SIM> {
  type SimScorer = Arc<SimScorerType<SIM>>;
  type IE<LR: LeafReader> = SlowImpactsEnum<MultiPhrasePostingsEnum<LRPosting<LR>>>;

  fn get_stats<IRC>(&mut self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Self::SimScorer>
  where
    IRC: IndexReaderContext + 'static,
  {
    if self.terms_data.term_stats_list.is_empty() {
      Ok(Arc::new(SimScorerType::<SIM>::B(SimScorerImpl)))
    } else {
      let collection_stats = searcher
        .collection_statistics(&self.base.field)?
        .ok_or_else(|| LuceneError::illegal_state("could not get collection stats"))?;
      Ok(Arc::new(SimScorerType::<SIM>::A(
        self.base.similarity.scorer(
          self.boost,
          &collection_stats,
          &self.terms_data.term_stats_list,
        )?,
      )))
    }
  }

  fn get_phrase_matcher<LR, const TOP_SCORES: bool>(
    &self,
    context: &LeafReaderContext<LR>,
    scorer: Self::SimScorer,
    expose_offsets: bool,
  ) -> PhraseMatcherResult<Self::IE<LR>, Self::SimScorer, TOP_SCORES>
  where
    LR: LeafReader,
  {
    let Some(field_terms) = context.reader().terms(&self.base.field)? else {
      return Ok(None);
    };
    let mut terms_enum = field_terms.iterator()?;
    let mut total_match_cost = 0.0;
    let mut postings_freqs = Vec::with_capacity(self.terms_data.term_data_per_position.len());
    let postings_flags = if expose_offsets { ALL } else { POSITIONS } as i32;

    for position in 0..self.query.phrase_terms.len() {
      let term_data = self.terms_data.get_term_data(position).ok_or_else(|| {
        LuceneError::illegal_state(format!("Missing phrase term data at position {position}"))
      })?;
      let Some(term_states) = term_data.get_term_states_for_segment(context.ord) else {
        // A missing term at any position prevents the phrase from matching in this segment.
        return Ok(None);
      };
      debug_assert!(!term_states.is_empty());
      let mut postings = Vec::with_capacity(term_states.len());
      for term in term_states {
        terms_enum.seek_exact_with_state(&term.term_bytes, &term.term_state)?;
        postings.push(terms_enum.postings_with_flags(None, postings_flags)?);
        total_match_cost += term_positions_cost(&mut terms_enum)?;
      }

      let postings_enum = if postings.len() == 1 {
        MultiPhrasePostingsEnum::Single(postings.remove(0))
      } else if expose_offsets {
        MultiPhrasePostingsEnum::UnionFull(UnionFullPostingsEnum::new(postings)?)
      } else {
        MultiPhrasePostingsEnum::Union(UnionPostingsEnum::new(postings)?)
      };
      postings_freqs.push(PostingsAndFreq::new(
        SlowImpactsEnum::new(postings_enum),
        position as i32,
        &term_data.terms,
      ));
    }

    let matcher = if self.query.slop == 0 {
      // Sort by increasing document frequency.
      postings_freqs.sort();
      PhraseMatcherEnum::Exact(ExactPhraseMatcher::new(
        postings_freqs,
        self.base.score_mode,
        scorer,
        total_match_cost,
      )?)
    } else {
      PhraseMatcherEnum::Sloppy(SloppyPhraseMatcher::new(
        postings_freqs,
        self.query.slop as usize,
        scorer,
        total_match_cost,
        expose_offsets,
      )?)
    };
    Ok(Some(matcher))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  fn explanation_query_field(&self) -> &str {
    ""
  }

  fn base(&self) -> &PhraseWeightMeta<SIM> {
    &self.base
  }
}

impl PartialEq for PhraseWildcardQuery {
  fn eq(&self, other: &Self) -> bool {
    self.slop == other.slop && self.phrase_terms == other.phrase_terms
  }
}

impl Eq for PhraseWildcardQuery {}

impl Hash for PhraseWildcardQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.slop.hash(state);
    self.phrase_terms.hash(state);
  }
}

impl Debug for PhraseWildcardQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for PhraseWildcardQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for PhraseWildcardQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

impl PhraseWildcardQuery {
  /// Collects term states and statistics for a single term without expansion.
  /// Only [`PhraseTerm::Single`] can use this simpler path, which needs no expansion limits.
  /// Records the data in `terms_data` and returns the number of matching segments.
  /// Zero lets the caller stop processing the phrase immediately.
  fn collect_single_term_data<IRC, SIM>(
    &self,
    term: &Term,
    searcher: &IndexSearcher<IRC, SIM>,
    segments: &mut Vec<&LeafReaderContext<IRCLeafReader<IRC>>>,
    position: usize,
    terms_data: &mut TermsData,
  ) -> Result<usize>
  where
    IRC: IndexReaderContext,
    SIM: Similarity,
  {
    terms_data
      .get_or_create_term_data(position)
      .terms
      .push(term.clone());
    let term_states = build_with_stats(searcher, term)?;

    // Collect the term state for each segment still under consideration.
    let mut num_matches = 0;
    let mut segment_index = 0;
    while segment_index < segments.len() {
      let segment = segments[segment_index];
      #[cfg(test)]
      TestCounters::inc_segment_use_count();
      let mut term_matches_in_segment = false;
      if let Some(terms) = segment.reader().terms(term.field())? {
        self.check_terms_have_positions(&terms)?;
        if let Some(mut state) = term_states.get(segment)?
          && let Some(term_state) = term_states.resolve(&mut state)?
        {
          term_matches_in_segment = true;
          num_matches += 1;
          terms_data.set_term_states_for_segment(
            position,
            segment.ord,
            vec![TermBytesTermState {
              term_bytes: term.bytes().clone(),
              term_state: term_state.as_ref().clone(),
            }],
          );
        }
      }
      if !term_matches_in_segment && self.should_optimize_segments() {
        // Remove this segment because the phrase cannot match on it.
        segments.remove(segment_index);
        #[cfg(test)]
        TestCounters::inc_segment_skip_count();
      } else {
        segment_index += 1;
      }
    }

    // Single-term statistics include all segments, including any pruned above.
    let doc_freq = term_states.doc_freq()?;
    if doc_freq > 0 {
      terms_data.term_stats_list.push(searcher.term_statistics(
        term.clone(),
        doc_freq,
        term_states.total_term_freq()?,
      )?);
    }
    Ok(num_matches)
  }

  /// Collects term states and statistics for a multi-term with expansion.
  /// Records them in `terms_data` at `position` and returns the number of expansions
  /// used across all segments, up to `max_expansions_for_term`. Zero means no segment
  /// matched and the caller can stop processing the phrase immediately.
  fn collect_multi_term_data<IRC, SIM>(
    &self,
    query: &MultiTermQuerySet,
    searcher: &IndexSearcher<IRC, SIM>,
    segments: &mut Vec<&LeafReaderContext<IRCLeafReader<IRC>>>,
    position: usize,
    max_expansions_for_term: i32,
    terms_data: &mut TermsData,
  ) -> Result<i32>
  where
    IRC: IndexReaderContext,
    SIM: Similarity,
  {
    terms_data.get_or_create_term_data(position);
    let mut term_stats_map = self.create_term_stats_map();
    let mut num_expansions = 0;
    let mut segment_index = 0;
    let mut should_stop_segment_iteration = false;
    while segment_index < segments.len() && !should_stop_segment_iteration {
      let segment = segments[segment_index];
      let remaining_expansions = max_expansions_for_term - num_expansions;
      debug_assert!(remaining_expansions >= 0);
      let term_states = self.collect_multi_term_data_for_segment(
        query,
        segment,
        remaining_expansions,
        &mut should_stop_segment_iteration,
        &mut term_stats_map,
      )?;
      if !term_states.is_empty() {
        let expansion_count = term_states.len() as i32;
        debug_assert!(expansion_count <= remaining_expansions);
        num_expansions += expansion_count;
        debug_assert!(num_expansions <= max_expansions_for_term);
        terms_data.set_term_states_for_segment(position, segment.ord, term_states);
        segment_index += 1;
      } else if self.should_optimize_segments() {
        // Remove this segment because the phrase cannot match on it.
        segments.remove(segment_index);
        #[cfg(test)]
        TestCounters::inc_segment_skip_count();
      } else {
        segment_index += 1;
      }
    }

    // Multi-term statistics only include segments where the term was expanded.
    self.collect_multi_term_stats(searcher, term_stats_map, terms_data, position)?;
    Ok(num_expansions)
  }

  fn should_optimize_segments(&self) -> bool {
    self.segment_optimization_enabled
  }

  /// Creates the term statistics map for one multi-term, keyed by expansion bytes.
  /// A specialized map could depend on the multi-term being expanded.
  fn create_term_stats_map(&self) -> BTreeMap<BytesRef<Vec<u8>>, TermStats> {
    BTreeMap::new()
  }

  /// Collects the expansions, term states and statistics for one segment.
  /// `remaining_expansions` limits the expansions allowed in this segment. When the
  /// budget runs out, sets `should_stop_segment_iteration` to tell the caller to stop
  /// visiting segments. `term_stats_map` accumulates each expansion's stats across segments.
  /// If the field is absent, this segment consumes no expansions.
  fn collect_multi_term_data_for_segment<LR: LeafReader>(
    &self,
    query: &MultiTermQuerySet,
    segment: &LeafReaderContext<LR>,
    mut remaining_expansions: i32,
    should_stop_segment_iteration: &mut bool,
    term_stats_map: &mut BTreeMap<BytesRef<Vec<u8>>, TermStats>,
  ) -> Result<Vec<TermBytesTermState>> {
    let Some(terms) = segment.reader().terms(&self.field)? else {
      // With no terms for this field, there is no enumerator to create.
      return Ok(Vec::new());
    };
    // Keep the field's terms alive while the concrete query enumerates them.
    dispatch_multi_term_query!(query, |query| {
      let mut terms_enum = self.create_terms_enum(query, &terms)?;
      #[cfg(test)]
      TestCounters::inc_segment_use_count();
      let mut term_states = Vec::new();
      // The terms enumerator advances before the expansion limit is checked.
      while let Some(term_bytes) = terms_enum.next()? {
        if remaining_expansions <= 0 {
          break;
        }
        let term_bytes = term_bytes.into_owned();
        // Collect this segment's statistics for the expansion.
        let term_stats = term_stats_map.entry(term_bytes.clone()).or_default();
        // Sum frequencies per term across segments, as TermStates does when it
        // builds term states and accumulates statistics.
        term_stats.add_stats(terms_enum.doc_freq()?, terms_enum.total_term_freq()?);
        // Retain this segment's state so the matcher can seek to the term.
        term_states.push(TermBytesTermState {
          term_bytes,
          term_state: terms_enum.term_state()?,
        });
        remaining_expansions -= 1;
        #[cfg(test)]
        TestCounters::inc_expansion_count();
      }
      debug_assert!(remaining_expansions >= 0);
      *should_stop_segment_iteration = remaining_expansions == 0;
      Ok(term_states)
    })
  }

  /// Creates the enumeration for the given multi-term and segment terms.
  fn create_terms_enum<'a, M: MultiTermQuery, T: Terms>(
    &self,
    query: &M,
    terms: &'a T,
  ) -> Result<M::TermsEnum<&'a T>> {
    self.check_terms_have_positions(terms)?;
    query.get_terms_enum(terms)
  }

  /// Converts `term_stats_map`, accumulated across segments, into term statistics
  /// in `terms_data`. Records each expanded term in the [`TermData`] for `position`.
  fn collect_multi_term_stats<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    term_stats_map: BTreeMap<BytesRef<Vec<u8>>, TermStats>,
    terms_data: &mut TermsData,
    position: usize,
  ) -> Result<()>
  where
    IRC: IndexReaderContext,
    SIM: Similarity,
  {
    let (term_stats_list, term_data_per_position) = (
      &mut terms_data.term_stats_list,
      &mut terms_data.term_data_per_position,
    );
    let term_data = term_data_per_position[position].get_or_insert_with(TermData::default);
    // Collect statistics for all terms and segments as MultiPhraseQuery does
    // when constructing its weight.
    for (term_bytes, stats) in term_stats_map {
      let term = Term::new(self.field.as_ref(), term_bytes);
      term_data.terms.push(term.clone());
      if stats.doc_freq > 0 {
        term_stats_list.push(searcher.term_statistics(
          term,
          stats.doc_freq,
          stats.total_term_freq,
        )?);
      }
    }
    Ok(())
  }

  fn check_terms_have_positions<T: Terms>(&self, terms: &T) -> Result<()> {
    if !terms.has_positions() {
      return Err(LuceneError::illegal_state(format!(
        "field \"{}\" was indexed without position data; cannot run PhraseWildcardQuery",
        self.field,
      )));
    }
    Ok(())
  }
}

/// Builds a [PhraseWildcardQuery].
pub struct Builder {
  field: Arc<str>,
  phrase_terms: Vec<PhraseTerm>,
  slop: i32,
  max_multi_term_expansions: i32,
  segment_optimization_enabled: bool,
}

impl Builder {
  /// Creates a builder for `field` with segment optimization enabled.
  ///
  /// `max_multi_term_expansions` applies to all multi-terms and segments together.
  /// Each segment's expansions count separately, and unused capacity carries over.
  /// See [Self::with_segment_optimization] for how this differs from per-term limits.
  pub fn new(field: &str, max_multi_term_expansions: i32) -> Self {
    Self::with_segment_optimization(field, max_multi_term_expansions, true)
  }

  /// Creates a builder for `field` with a shared expansion budget.
  ///
  /// `max_multi_term_expansions` limits expansions across all multi-terms and
  /// segments. Each segment contributes its own expansions, and unused credits
  /// carry forward. [MultiPhraseQuery](crate::core::search::multi_phrase_query::MultiPhraseQuery)
  /// and [SpanMultiTermQueryWrapper](crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper)
  /// use a per-multi-term expansion limit.
  ///
  /// `segment_optimization_enabled` skips further analysis of a segment as
  /// soon as a phrase term is absent. This reduces work and can change scores.
  /// The result ranking usually stays the same.
  pub fn with_segment_optimization(
    field: &str,
    max_multi_term_expansions: i32,
    segment_optimization_enabled: bool,
  ) -> Self {
    Self {
      field: Arc::from(field),
      phrase_terms: Vec::new(),
      slop: 0,
      max_multi_term_expansions,
      segment_optimization_enabled,
    }
  }

  /// Adds a single term at the next position in the phrase.
  pub fn add_term_bytes<B: Into<BytesRef<Vec<u8>>>>(&mut self, term_bytes: B) -> Result<&mut Self> {
    self.add_term(Term::new(self.field.as_ref(), term_bytes))
  }

  /// Adds a single term at the next position in the phrase.
  pub fn add_term<T: Into<Term>>(&mut self, term: T) -> Result<&mut Self> {
    let term = term.into();
    if term.field() != self.field.as_ref() {
      return Err(LuceneError::illegal_argument(format!(
        "Term field \"{}\" cannot be different from the PhraseWildcardQuery field \"{}\"",
        term.field(),
        self.field
      )));
    }
    self.phrase_terms.push(PhraseTerm::Single(term));
    Ok(self)
  }

  /// Adds a multi-term query at the next position in the phrase. Any term
  /// returned by its enumeration can match at that position (a disjunction).
  pub fn add_multi_term<T: Into<MultiTermQuerySet>>(&mut self, query: T) -> Result<&mut Self> {
    let query = query.into();
    if query.get_field() != self.field.as_ref() {
      let class = dispatch_multi_term_query!(&query, |query| std::any::type_name_of_val(query));
      let class = class.rsplit("::").next().unwrap_or(class);
      return Err(LuceneError::illegal_argument(format!(
        "{class} field \"{}\" cannot be different from the PhraseWildcardQuery field \"{}\"",
        query.get_field(),
        self.field
      )));
    }
    self.phrase_terms.push(PhraseTerm::Multi(Box::new(query)));
    Ok(self)
  }

  /// Sets the phrase slop.
  pub fn set_slop(&mut self, slop: i32) -> Result<&mut Self> {
    if slop < 0 {
      return Err(LuceneError::illegal_argument(
        "slop value cannot be negative",
      ));
    }
    self.slop = slop;
    Ok(self)
  }

  /// Builds a [PhraseWildcardQuery].
  pub fn build(self) -> PhraseWildcardQuery {
    PhraseWildcardQuery::new(
      self.field,
      self.phrase_terms.into(),
      self.slop,
      self.max_multi_term_expansions,
      self.segment_optimization_enabled,
    )
  }
}

/// Lightweight, immutable alternatives for a phrase position. The index in the query
/// provides the position. [TermsData] keeps expansion state in the weight, leaving the
/// query itself small, immutable and safe to use as a cache key.
#[derive(Clone, PartialEq, Eq, Hash)]
enum PhraseTerm {
  /// A term that requires no expansion.
  Single(Term),
  /// A query that can expand to multiple terms.
  Multi(Box<MultiTermQuerySet>),
}

impl PhraseTerm {
  fn get_query(&self) -> Query {
    match self {
      Self::Single(term) => TermQuery::new(term.clone()).into(),
      Self::Multi(query) => query.as_ref().clone().into(),
    }
  }

  fn write_to(&self, buffer: &mut String) -> Result<()> {
    match self {
      Self::Single(term) => buffer.push_str(&term.text()?),
      Self::Multi(query) => buffer.push_str(&query.to_string(query.get_field())?),
    }
    Ok(())
  }
}

/// Holds the term states and statistics for all matched terms, across every
/// phrase position and segment.
struct TermsData {
  num_segments: usize,
  term_stats_list: Vec<TermStatistics>,
  term_data_per_position: Vec<Option<TermData>>,
  num_terms_matching: usize,
}

impl TermsData {
  fn new(num_terms: usize, num_segments: usize) -> Self {
    Self {
      num_segments,
      term_stats_list: Vec::new(),
      term_data_per_position: (0..num_terms).map(|_| None).collect(),
      num_terms_matching: 0,
    }
  }

  fn get_or_create_term_data(&mut self, position: usize) -> &mut TermData {
    self.term_data_per_position[position].get_or_insert_with(TermData::default)
  }

  fn get_term_data(&self, position: usize) -> Option<&TermData> {
    self.term_data_per_position[position].as_ref()
  }

  fn are_all_terms_matching(&self) -> bool {
    debug_assert!(self.num_terms_matching <= self.term_data_per_position.len());
    self.num_terms_matching == self.term_data_per_position.len()
  }

  // The owner provides the shared segment count and match counter to TermData.
  fn set_term_states_for_segment(
    &mut self,
    position: usize,
    segment_ord: usize,
    term_states: Vec<TermBytesTermState>,
  ) {
    self.term_data_per_position[position]
      .get_or_insert_with(TermData::default)
      .set_term_states_for_segment(
        self.num_segments,
        &mut self.num_terms_matching,
        segment_ord,
        term_states,
      );
  }
}

/// Holds the matched terms and their states across all segments for one phrase position.
#[derive(Default)]
struct TermData {
  term_states_per_segment: Vec<Option<Vec<TermBytesTermState>>>,
  terms: Vec<Term>,
}

impl TermData {
  /// Records the collected term states for a segment. The first such segment
  /// also marks this phrase position as matching.
  fn set_term_states_for_segment(
    &mut self,
    num_segments: usize,
    num_terms_matching: &mut usize,
    segment_ord: usize,
    term_states: Vec<TermBytesTermState>,
  ) {
    if self.term_states_per_segment.is_empty() {
      self
        .term_states_per_segment
        .resize_with(num_segments, || None);
      *num_terms_matching += 1;
    }
    self.term_states_per_segment[segment_ord] = Some(term_states);
  }

  /// Returns the states for this segment, or `None` if the position has no
  /// matching term in the segment.
  fn get_term_states_for_segment(&self, segment_ord: usize) -> Option<&[TermBytesTermState]> {
    debug_assert!(
      !self.term_states_per_segment.is_empty(),
      "A phrase position with no term state should have stopped the query"
    );
    self.term_states_per_segment[segment_ord].as_deref()
  }
}

/// Holds term bytes and the associated state in a segment.
struct TermBytesTermState {
  term_bytes: BytesRef<Vec<u8>>,
  term_state: TermStateEnum,
}

/// Accumulates the document frequency and total term frequency of an expanded term.
#[derive(Default)]
struct TermStats {
  doc_freq: i32,
  total_term_freq: i64,
}

impl TermStats {
  fn add_stats(&mut self, doc_freq: i32, total_term_freq: i64) {
    self.doc_freq = self.doc_freq.wrapping_add(doc_freq);
    if self.total_term_freq >= 0 && total_term_freq >= 0 {
      self.total_term_freq = self.total_term_freq.wrapping_add(total_term_freq);
    } else {
      self.total_term_freq = -1;
    }
  }
}

/// Orders segments by ascending term count. Smaller segments are less likely
/// to match a term and can leave more expansion credits for later segments.
struct SegmentTermsSizeComparator<'a> {
  field: &'a str,
}

impl SegmentTermsSizeComparator<'_> {
  fn create_terms_size_sorted_copy_of<'a, LR: LeafReader>(
    &self,
    leaves: &'a [LeafReaderContext<LR>],
  ) -> Result<Vec<&'a LeafReaderContext<LR>>> {
    let mut segments: Vec<_> = leaves.iter().collect();
    if segments.len() > 1 {
      // Load the fallible sizes before the stable sort. Equal sizes preserve
      // the reader's segment order.
      let mut sizes = Vec::with_capacity(segments.len());
      for segment in &segments {
        sizes.push(self.get_terms_size(segment)?);
      }
      segments.sort_by_key(|segment| sizes[segment.ord]);
    }
    Ok(segments)
  }

  fn get_terms_size<LR: LeafReader>(&self, segment: &LeafReaderContext<LR>) -> Result<i64> {
    get_terms(segment.reader(), self.field)?.size()
  }
}

#[cfg(test)]
/// Test-only counters for assertions about term expansion and segment traversal.
/// Both the counters and their increments are compiled only under `cfg(test)`.
#[derive(Clone, Copy, Default)]
pub(crate) struct TestCounters {
  pub(crate) single_term_analysis_count: i64,
  pub(crate) multi_term_analysis_count: i64,
  pub(crate) expansion_count: i64,
  pub(crate) segment_use_count: i64,
  pub(crate) segment_skip_count: i64,
  pub(crate) query_early_stop_count: i64,
}

#[cfg(test)]
thread_local! {
  // Unit tests run concurrently, so each test observes its own expansions.
  static COUNTERS: Cell<TestCounters> = Cell::new(TestCounters::default());
}

#[cfg(test)]
impl TestCounters {
  pub(crate) fn get() -> Self {
    COUNTERS.get()
  }

  fn inc_single_term_analysis_count() {
    Self::update(|counters| counters.single_term_analysis_count += 1);
  }

  fn inc_multi_term_analysis_count() {
    Self::update(|counters| counters.multi_term_analysis_count += 1);
  }

  fn inc_expansion_count() {
    Self::update(|counters| counters.expansion_count += 1);
  }

  fn inc_segment_use_count() {
    Self::update(|counters| counters.segment_use_count += 1);
  }

  fn inc_segment_skip_count() {
    Self::update(|counters| counters.segment_skip_count += 1);
  }

  fn inc_query_early_stop_count() {
    Self::update(|counters| counters.query_early_stop_count += 1);
  }

  pub(crate) fn clear() {
    COUNTERS.set(Self::default());
  }

  fn update<F: FnOnce(&mut Self)>(update: F) {
    let mut counters = Self::get();
    update(&mut counters);
    COUNTERS.set(counters);
  }

  // fn print_test_counters(&self, terms_data: &TermsData) {
  //   println!("single_term_analysis_count={}", self.single_term_analysis_count);
  //   println!("multi_term_analysis_count={}", self.multi_term_analysis_count);
  //   println!("expansion_count={}", self.expansion_count);
  //   println!("segment_use_count={}", self.segment_use_count);
  //   println!("segment_skip_count={}", self.segment_skip_count);
  //   println!("query_early_stop_count={}", self.query_early_stop_count);
  //   println!("matching positions={}", terms_data.num_terms_matching);
  //   println!("segments={}", terms_data.num_segments);
  // }
}
