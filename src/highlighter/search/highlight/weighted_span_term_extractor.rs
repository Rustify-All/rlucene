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
use super::highlighter_input::{HighlighterStream, TermVectorReader};
use super::offset_limit_token_filter::OffsetLimitTokenFilter;
use super::position_span::PositionSpan;
use super::term_vector_leaf_reader::TermVectorLeafReader;
use super::token_stream_from_term_vector::TokenStreamFromTermVector;
use super::weighted_span_term::WeightedSpanTerm;
use crate::core::analysis::caching_token_filter::CachingTokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamEnum2};
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::index_reader::{IndexReader, IndexReaderBase, LeafReaderContextKind};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_metadata::LeafMetaData;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::terms::Terms;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::search::multi_term_query::{
  MultiTermQuerySet, RewriteMethod, SCORING_BOOLEAN_REWRITE, dispatch_multi_term_query,
};
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_visitor::term_collector;
use crate::core::search::score_mode::ScoreMode;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::io_utils::IOUtils;
use crate::memory::index::memory::memory_index::MemoryIndex;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use std::collections::{HashMap, HashSet, hash_map::Entry};
use std::fmt::{self, Display, Formatter};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

type ExtractorStream<TS> = TokenStreamEnum2<TS, CachingTokenFilter<OffsetLimitTokenFilter<TS>>>;
/// Recursive rewrites share the reader. Its concrete
/// context only becomes known when get_leaf_context first inspects the stream.
pub(super) struct ExtractionReader(Option<Arc<dyn ExtractionLeafContext>>);

impl ExtractionReader {
  pub(super) fn from_term_vector<T: Terms + Send + Sync + 'static>(
    stream: &TokenStreamFromTermVector<T>,
  ) -> Result<Self> {
    let terms = stream.get_term_vector_terms();
    if terms.has_positions() && terms.has_offsets() {
      let reader =
        TermVectorLeafReader::from_shared_terms(FIELD_NAME, stream.share_term_vector_terms())?;
      return Self::from_leaf_reader(reader);
    }
    Ok(Self(None))
  }

  fn from_leaf_reader<R: LeafReader + Send + Sync + 'static>(reader: R) -> Result<Self> {
    // Wrap the reader so that all queries use a common field.
    let reader = DelegatingLeafReader::new(reader)?;
    Ok(Self(Some(Arc::new(reader.get_context()?))))
  }

  fn close(&self) -> Result<()> {
    if let Some(context) = &self.0 {
      context.close()?;
    }
    Ok(())
  }
}

trait ExtractionLeafContext: Send + Sync {
  fn rewrite(self: Arc<Self>, query: &Query) -> Result<Option<Query>>;
  fn collect_span_terms(
    self: Arc<Self>,
    span_query: SpanQueryEnum,
    must_rewrite_query: bool,
  ) -> Result<(HashSet<Term>, Vec<PositionSpan>)>;
  fn collect_terms(
    self: Arc<Self>,
    query: &Query,
    non_weighted_terms: &mut HashSet<Term>,
  ) -> Result<()>;
  fn ensure_open(&self) -> Result<()>;
  fn close(&self) -> Result<()>;
}

impl<R: LeafReader + Send + Sync + 'static> ExtractionLeafContext
  for LeafReaderContext<DelegatingLeafReader<R>>
{
  fn rewrite(self: Arc<Self>, query: &Query) -> Result<Option<Query>> {
    let searcher = IndexSearcher::new(self)?;
    if let Query::MultiTermQuery(q) = query {
      Ok(Some(match q {
        MultiTermQuerySet::Fuzzy(fuzzy) => {
          fuzzy.rewrite_with(&searcher, &SCORING_BOOLEAN_REWRITE)?
        },
        _ => dispatch_multi_term_query!(q, |mtq| SCORING_BOOLEAN_REWRITE.rewrite(&searcher, mtq))?,
      }))
    } else {
      query.rewrite(&searcher)
    }
  }

  fn collect_span_terms(
    self: Arc<Self>,
    span_query: SpanQueryEnum,
    must_rewrite_query: bool,
  ) -> Result<(HashSet<Term>, Vec<PositionSpan>)> {
    let mut searcher = IndexSearcher::new(self)?;
    searcher.set_query_cache(None);
    let query = if must_rewrite_query {
      SpanQueryEnum::from_query(searcher.rewrite(span_query)?)
        .ok_or_else(|| LuceneError::illegal_state("span query rewrote to a non-span query"))?
    } else {
      span_query
    };

    let mut non_weighted_terms = HashSet::new();
    query.visit(&mut term_collector(&mut non_weighted_terms))?;
    if non_weighted_terms.is_empty() {
      return Ok((non_weighted_terms, Vec::new()));
    }

    let mut span_positions = Vec::new();
    let context = searcher.get_top_reader_context();
    let rewritten = SpanQueryEnum::from_query(searcher.rewrite(query)?)
      .ok_or_else(|| LuceneError::illegal_state("span query rewrote to a non-span query"))?;
    let w = rewritten.create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?;
    let Some(mut spans) = w.get_spans(context, Postings::Positions)? else {
      return Ok((non_weighted_terms, span_positions));
    };
    let accept_docs = context.reader().get_live_docs()?;
    // Collect span positions.
    while spans.next_doc()? != NO_MORE_DOCS {
      if let Some(bits) = &accept_docs
        && !bits.get(spans.doc_id() as usize)?
      {
        continue;
      }
      while spans.next_start_position()? != NO_MORE_POSITIONS {
        span_positions.push(PositionSpan::new(
          spans.start_position(),
          spans.end_position() - 1,
        ));
      }
    }
    Ok((non_weighted_terms, span_positions))
  }

  fn collect_terms(
    self: Arc<Self>,
    query: &Query,
    non_weighted_terms: &mut HashSet<Term>,
  ) -> Result<()> {
    let searcher = IndexSearcher::new(self)?;
    searcher
      .rewrite_borrowed(query)?
      .visit(&mut term_collector(non_weighted_terms))
  }

  fn ensure_open(&self) -> Result<()> {
    self.reader().ensure_open()
  }

  fn close(&self) -> Result<()> {
    self.reader().close()
  }
}

/// Implements custom handling of wrapped or unknown queries through static dispatch.
/// A custom implementation can call [`WeightedSpanTermExtractorDefaults::extract`]
/// to delegate to the default implementation. Nested queries still go through the override.
pub trait WeightedSpanTermExtractorBase: Sized {
  fn extract<TS: TokenStream<Attrs = Attributes>>(
    owner: &mut WeightedSpanTermExtractor<TS, Self>,
    query: &Query,
    boost: f32,
    terms: &mut PositionCheckingMap,
  ) -> Result<()> {
    WeightedSpanTermExtractorDefaults::extract(owner, query, boost, terms)
  }

  fn is_query_unsupported(class_name: &str) -> bool {
    WeightedSpanTermExtractorDefaults::is_query_unsupported(class_name)
  }

  fn extract_unknown_query<TS: TokenStream<Attrs = Attributes>>(
    owner: &mut WeightedSpanTermExtractor<TS, Self>,
    query: &Query,
    terms: &mut PositionCheckingMap,
  ) -> Result<()> {
    WeightedSpanTermExtractorDefaults::extract_unknown_query(owner, query, terms)
  }

  fn extract_weighted_span_terms<TS: TokenStream<Attrs = Attributes>>(
    owner: &mut WeightedSpanTermExtractor<TS, Self>,
    terms: &mut PositionCheckingMap,
    span_query: SpanQueryEnum,
    boost: f32,
  ) -> Result<()> {
    owner.extract_weighted_span_terms(terms, span_query, boost)
  }

  fn extract_weighted_terms<TS: TokenStream<Attrs = Attributes>>(
    owner: &mut WeightedSpanTermExtractor<TS, Self>,
    terms: &mut PositionCheckingMap,
    query: &Query,
    boost: f32,
  ) -> Result<()> {
    owner.extract_weighted_terms(terms, query, boost)
  }

  fn field_name_comparator<TS: TokenStream<Attrs = Attributes>>(
    owner: &WeightedSpanTermExtractor<TS, Self>,
    field_name_to_check: &str,
  ) -> bool {
    owner.field_name_comparator(field_name_to_check)
  }

  fn collect_span_query_fields<'a, TS: TokenStream<Attrs = Attributes>>(
    owner: &'a WeightedSpanTermExtractor<TS, Self>,
    span_query: &'a SpanQueryEnum,
    field_names: &mut HashSet<&'a str>,
  ) {
    owner.collect_span_query_fields(span_query, field_names);
  }

  fn must_rewrite_query<TS: TokenStream<Attrs = Attributes>>(
    owner: &WeightedSpanTermExtractor<TS, Self>,
    span_query: &SpanQueryEnum,
  ) -> bool {
    owner.must_rewrite_query(span_query)
  }
}

pub struct WeightedSpanTermExtractorDefaults;
impl WeightedSpanTermExtractorBase for WeightedSpanTermExtractorDefaults {}

/// Extracts [`WeightedSpanTerm`] values from a [`Query`] according to which
/// of its terms occur in the supplied [`TokenStream`].
///
/// To support additional queries, implement [`WeightedSpanTermExtractorBase`].
/// Override [`extract`](WeightedSpanTermExtractorBase::extract) to unwrap a query or
/// delegate to another query and
/// [`extract_unknown_query`](WeightedSpanTermExtractorBase::extract_unknown_query)
/// to handle custom leaf queries.
///
/// In this example, `wrapped` and `leaf_term` recognize the application's queries.
/// A wrapper preserves the boost of its inner query. A custom leaf contributes
/// a term with weight 1. The map uses the term text as its lookup key.
///
/// ```no_run
/// use rlucene::core::analysis::token_stream::TokenStream;
/// use rlucene::core::index::term::Term;
/// use rlucene::core::search::query::Query;
/// use rlucene::core::util::{attribute_source::Attributes, error::lucene_error::Result};
/// use rlucene::highlighter::search::highlight::{
///     weighted_span_term::WeightedSpanTerm,
///     weighted_span_term_extractor::{
///         PositionCheckingMap, WeightedSpanTermExtractor,
///         WeightedSpanTermExtractorBase, WeightedSpanTermExtractorDefaults,
///     },
/// };
///
/// struct CustomQueries {
///     wrapped: fn(&Query) -> Option<&Query>,
///     leaf_term: fn(&Query) -> Option<&Term>,
/// }
///
/// impl WeightedSpanTermExtractorBase for CustomQueries {
///     fn extract<TS: TokenStream<Attrs = Attributes>>(
///         owner: &mut WeightedSpanTermExtractor<TS, Self>,
///         query: &Query,
///         boost: f32,
///         terms: &mut PositionCheckingMap,
///     ) -> Result<()> {
///         if let Some(inner) = (owner.hook.wrapped)(query) {
///             Self::extract(owner, inner, boost, terms)
///         } else {
///             WeightedSpanTermExtractorDefaults::extract(owner, query, boost, terms)
///         }
///     }
///
///     fn extract_unknown_query<TS: TokenStream<Attrs = Attributes>>(
///         owner: &mut WeightedSpanTermExtractor<TS, Self>,
///         query: &Query,
///         terms: &mut PositionCheckingMap,
///     ) -> Result<()> {
///         if let Some(term) = (owner.hook.leaf_term)(query) {
///             let text = term.text()?;
///             let weighted = WeightedSpanTerm::new(1.0, text.as_ref());
///             terms.put(text.into_owned(), weighted);
///         }
///         Ok(())
///     }
/// }
///
/// fn extractor<TS: TokenStream<Attrs = Attributes>>(
///     hooks: CustomQueries,
/// ) -> WeightedSpanTermExtractor<TS, CustomQueries> {
///     WeightedSpanTermExtractor::with_hook(None, hooks)
/// }
/// ```
pub struct WeightedSpanTermExtractor<TS, H = WeightedSpanTermExtractorDefaults> {
  pub hook: H,
  field_name: Option<String>,
  token_stream: Option<ExtractorStream<TS>>, // Set by get_weighted_span_terms*.
  term_vector_reader: Option<TermVectorReader<TS>>,
  default_field: Option<String>,
  expand_multi_term_query: bool,
  internal_reader: ExtractionReader,
  cached_token_stream: bool,
  wrap_to_caching: bool,
  max_doc_chars_to_analyze: i32,
  use_payloads: bool,
}

impl<TS: TokenStream<Attrs = Attributes>> WeightedSpanTermExtractor<TS> {
  pub fn new() -> Self {
    Self::with_default_field(None)
  }

  pub fn with_default_field(default_field: Option<&str>) -> Self {
    Self::with_hook(default_field, WeightedSpanTermExtractorDefaults)
  }
}

impl<TS: TokenStream<Attrs = Attributes>, H: WeightedSpanTermExtractorBase>
  WeightedSpanTermExtractor<TS, H>
{
  pub fn with_hook(default_field: Option<&str>, hook: H) -> Self {
    Self {
      hook,
      field_name: None,
      token_stream: None,
      term_vector_reader: None,
      default_field: default_field.map(str::to_owned),
      expand_multi_term_query: false,
      internal_reader: ExtractionReader(None),
      cached_token_stream: false,
      wrap_to_caching: true,
      max_doc_chars_to_analyze: 0,
      use_payloads: false,
    }
  }
}

impl WeightedSpanTermExtractorDefaults {
  /// Fills `terms` with [`WeightedSpanTerm`] values extracted from `query`.
  /// Returns an error if a low-level I/O operation fails.
  pub fn extract<TS: TokenStream<Attrs = Attributes>, H: WeightedSpanTermExtractorBase>(
    owner: &mut WeightedSpanTermExtractor<TS, H>,
    query: &Query,
    boost: f32,
    terms: &mut PositionCheckingMap,
  ) -> Result<()> {
    match query {
      Query::Boost(q) => H::extract(owner, q.get_query(), boost * q.get_boost(), terms)?,
      Query::Boolean(q) => {
        for clause in q.clauses() {
          if !clause.is_prohibited() {
            H::extract(owner, &clause.query, boost, terms)?;
          }
        }
      },
      Query::Phrase(phrase_query) => {
        let phrase_query_terms = phrase_query.get_terms();
        if phrase_query_terms.len() == 1 {
          H::extract_weighted_span_terms(
            owner,
            terms,
            SpanTermQuery::new(phrase_query_terms[0].clone()).into(),
            boost,
          )?;
        } else {
          let mut clauses = Vec::with_capacity(phrase_query_terms.len());
          for term in phrase_query_terms {
            clauses.push(SpanTermQuery::new(term.clone()).into());
          }

          // Sum position increments beyond one.
          let mut position_gaps = 0;
          let positions = phrase_query.get_positions();
          if positions.len() >= 2 {
            // Positions are nondecreasing. Clamp the number of gaps to zero when terms share a
            // position and the computed gap count is negative.
            position_gaps = 0.max(
              (positions[positions.len() - 1] as i32)
                .wrapping_sub(positions[0] as i32)
                .wrapping_sub(positions.len() as i32)
                .wrapping_add(1),
            );
          }

          // If the original slop is zero, require the terms to be in order.
          let in_order = phrase_query.get_slop() == 0;
          let sp = SpanNearQuery::new(
            clauses,
            (phrase_query.get_slop() as i32).wrapping_add(position_gaps),
            in_order,
          )?;
          H::extract_weighted_span_terms(owner, terms, sp.into(), boost)?;
        }
      },
      Query::IndexOrDocValues(q) => {
        let index_query = q.get_index_query();
        H::extract(owner, index_query, boost, terms)?;
      },
      Query::Term(_) | Query::Synonym(_) => H::extract_weighted_terms(owner, terms, query, boost)?,
      _ if let Some(span_query) = SpanQueryEnum::from_query_ref(query) => {
        H::extract_weighted_span_terms(owner, terms, span_query, boost)?;
      },
      Query::ConstantScore(q) => H::extract(owner, q.get_query(), boost, terms)?,
      Query::CommonTerms(_) => {
        // Specialized since rewriting would change the resulting query.
        // This query is index sensitive.
        H::extract_weighted_terms(owner, terms, query, boost)?;
      },
      Query::DisjunctionMax(q) => {
        for (clause, &count) in q.get_disjuncts() {
          for _ in 0..count {
            H::extract(owner, clause, boost, terms)?;
          }
        }
      },
      Query::MultiPhrase(mpq) => {
        let term_arrays = mpq.get_term_arrays();
        let positions = mpq.get_positions();
        if !positions.is_empty() {
          let mut max_position = positions[positions.len() - 1];
          for &pos in &positions[..positions.len() - 1] {
            if pos > max_position {
              max_position = pos;
            }
          }

          let mut disjunct_lists: Vec<Option<Vec<SpanQueryEnum>>> =
            vec![
              None;
              usize::try_from(max_position.wrapping_add(1))
                .map_err(|_| LuceneError::illegal_argument("negative span array length"))?
            ];
          let mut distinct_positions = 0;
          for (i, term_array) in term_arrays.iter().enumerate() {
            let disjuncts = disjunct_lists
              .get_mut(positions[i] as usize)
              .ok_or_else(|| LuceneError::array_index_out_of_bounds(positions[i].to_string()))?
              .get_or_insert_with(|| {
                distinct_positions += 1;
                Vec::with_capacity(term_array.len())
              });
            for term in term_array {
              disjuncts.push(SpanTermQuery::new(term.clone()).into());
            }
          }

          let mut position_gaps = 0;
          let mut clauses: Vec<SpanQueryEnum> = Vec::with_capacity(distinct_positions);
          for disjuncts in disjunct_lists {
            if let Some(disjuncts) = disjuncts {
              clauses.push(SpanOrQuery::new(disjuncts)?.into());
            } else {
              position_gaps += 1;
            }
          }

          if clauses.len() == 1 {
            H::extract_weighted_span_terms(owner, terms, clauses.remove(0), boost)?;
          } else {
            let slop = mpq.get_slop();
            let in_order = slop == 0;
            let sp = SpanNearQuery::new(clauses, slop.wrapping_add(position_gaps), in_order)?;
            H::extract_weighted_span_terms(owner, terms, sp.into(), boost)?;
          }
        }
      },
      Query::MatchAllDocs(_) => {}, // No terms to highlight.
      Query::FieldExists(_) => {},  // Field presence supplies no terms.
      Query::FunctionScore(q) => H::extract(owner, q.get_wrapped_query(), boost, terms)?,
      _ if H::is_query_unsupported(query.name()) => {}, // Skip unsupported queries.
      _ => {
        if let Query::MultiTermQuery(q) = query
          && (!owner.expand_multi_term_query || !H::field_name_comparator(owner, q.get_field()))
        {
          return Ok(());
        }
        let rewritten = owner.get_leaf_context()?.rewrite(query)?;
        if let Some(rewritten) = rewritten {
          // Only rewrite once and then flatten again. A custom implementation
          // or the next recursive call may treat the rewritten query specially.
          H::extract(owner, &rewritten, boost, terms)?;
        } else {
          H::extract_unknown_query(owner, query, terms)?;
        }
      },
    }
    Ok(())
  }

  fn is_query_unsupported(class_name: &str) -> bool {
    // Spatial queries do not support highlighting.
    if class_name.starts_with("org.apache.lucene.spatial.") {
      return true;
    }
    // Spatial3d queries are also not supported.
    if class_name.starts_with("org.apache.lucene.spatial3d.") {
      return true;
    }
    false
  }

  pub fn extract_unknown_query<
    TS: TokenStream<Attrs = Attributes>,
    H: WeightedSpanTermExtractorBase,
  >(
    _owner: &mut WeightedSpanTermExtractor<TS, H>,
    _query: &Query,
    _terms: &mut PositionCheckingMap,
  ) -> Result<()> {
    // Implement this hook to extract terms from custom queries.
    Ok(())
  }
}

impl<TS: TokenStream<Attrs = Attributes>, H: WeightedSpanTermExtractorBase>
  WeightedSpanTermExtractor<TS, H>
{
  /// Fills `terms` with [`WeightedSpanTerm`] values extracted from `span_query`.
  /// Returns an error if a low-level I/O operation fails.
  pub fn extract_weighted_span_terms(
    &mut self,
    terms: &mut PositionCheckingMap,
    span_query: SpanQueryEnum,
    boost: f32,
  ) -> Result<()> {
    let mut query_field_names = HashSet::new();
    H::collect_span_query_fields(self, &span_query, &mut query_field_names);
    if let Some(field) = self.field_name.as_deref()
      && !query_field_names.contains(field)
      && self
        .default_field
        .as_deref()
        .is_none_or(|default| !query_field_names.contains(default))
    {
      return Ok(());
    }
    let must_rewrite_query = H::must_rewrite_query(self, &span_query);
    let (non_weighted_terms, span_positions) = self
      .get_leaf_context()?
      .collect_span_terms(span_query, must_rewrite_query)?;
    if span_positions.is_empty() {
      return Ok(());
    }
    for query_term in non_weighted_terms {
      if H::field_name_comparator(self, query_term.field()) {
        let term_text = query_term.text()?;
        match terms.0.get_mut(term_text.as_ref()) {
          None => {
            let mut weighted_span_term = WeightedSpanTerm::new(boost, term_text.as_ref());
            weighted_span_term.add_position_spans(&span_positions);
            weighted_span_term.position_sensitive = true;
            terms.put(term_text.into_owned(), weighted_span_term);
          },
          Some(weighted_span_term) => {
            if !span_positions.is_empty() {
              weighted_span_term.add_position_spans(&span_positions);
            }
          },
        }
      }
    }
    Ok(())
  }

  /// Fills `terms` with [`WeightedSpanTerm`] values extracted from `query`.
  /// Returns an error if a low-level I/O operation fails.
  pub fn extract_weighted_terms(
    &mut self,
    terms: &mut PositionCheckingMap,
    query: &Query,
    boost: f32,
  ) -> Result<()> {
    let mut non_weighted_terms = HashSet::new();
    self
      .get_leaf_context()?
      .collect_terms(query, &mut non_weighted_terms)?;
    for query_term in non_weighted_terms {
      if H::field_name_comparator(self, query_term.field()) {
        let text = query_term.text()?;
        let weighted_span_term = WeightedSpanTerm::new(boost, text.as_ref());
        terms.put(text.into_owned(), weighted_span_term);
      }
    }
    Ok(())
  }

  /// Necessary for matches against the default field.
  pub fn field_name_comparator(&self, field_name_to_check: &str) -> bool {
    self.field_name.is_none()
      || self.field_name.as_deref() == Some(field_name_to_check)
      || self.default_field.as_deref() == Some(field_name_to_check)
  }

  fn get_leaf_context(&mut self) -> Result<Arc<dyn ExtractionLeafContext>> {
    let internal_reader = &mut self.internal_reader;
    if internal_reader.0.is_none() {
      let Some(TokenStreamEnum2::A(stream)) = self.token_stream.as_mut() else {
        return Err(LuceneError::illegal_state(
          "token stream has not been initialized",
        ));
      };
      let mut cache_it = self.wrap_to_caching && !stream.is_caching_token_filter();

      // A bare term-vector stream can use its underlying terms. A caching
      // filter around the stream hides the vector.
      if let Some(open_reader) = self.term_vector_reader
        && let Some(reader) = open_reader(stream)?
      {
        cache_it = false;
        *internal_reader = reader;
      }

      // Use MemoryIndex to index and invert this stream now.
      if internal_reader.0.is_none() {
        let mut indexer = MemoryIndex::with_options(true, self.use_payloads)?; // Optional payloads.
        if cache_it {
          debug_assert!(!self.cached_token_stream);
          let Some(TokenStreamEnum2::A(input)) = self.token_stream.take() else {
            return Err(LuceneError::illegal_state(
              "missing input stream for caching",
            ));
          };
          let cached = CachingTokenFilter::new(OffsetLimitTokenFilter::new(
            input,
            self.max_doc_chars_to_analyze,
          ));
          let TokenStreamEnum2::B(stream) = self.token_stream.insert(TokenStreamEnum2::B(cached))
          else {
            return Err(LuceneError::illegal_state("missing caching token filter"));
          };
          self.cached_token_stream = true;
          indexer.add_field_stream(FIELD_NAME, stream)?;
        } else {
          indexer.add_field_stream(
            FIELD_NAME,
            &mut OffsetLimitTokenFilter::new(stream, self.max_doc_chars_to_analyze),
          )?;
        }
        let searcher = indexer.create_searcher()?;
        // MemoryIndex has only an atomic context.
        let reader = searcher.reader_context.into_reader();
        *internal_reader = ExtractionReader::from_leaf_reader(reader)?;
      }
    }
    let context = internal_reader
      .0
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("leaf reader not initialized"))?;
    context.ensure_open()?;
    Ok(Arc::clone(context))
  }
}

// Delegate the field lookups to a single field in the wrapped leaf reader.
// This lets us build that field just once instead of N times.
struct DelegatingLeafReader<R> {
  base: IndexReaderBase,
  input: R,
}

const FIELD_NAME: &str = "shadowed_field";

impl<R: LeafReader> DelegatingLeafReader<R> {
  fn new(input: R) -> Result<Self> {
    let base = IndexReaderBase::new();
    input.register_parent_reader(&base)?;
    Ok(Self { base, input })
  }
}

impl<R: LeafReader> LeafReader for DelegatingLeafReader<R> {
  fn get_field_infos(&self) -> Result<Arc<FieldInfos>> {
    Err(LuceneError::unsupported_operation("")) // TODO: Merge field metadata.
  }

  type Terms = R::Terms;
  fn terms(&self, _field: &str) -> Result<Option<Self::Terms>> {
    self.ensure_open()?;
    self.input.terms(FIELD_NAME)
  }

  type NumericDocValues = R::NumericDocValues;
  fn get_numeric_doc_values(&self, _field: &str) -> Result<Option<Self::NumericDocValues>> {
    self.ensure_open()?;
    self.input.get_numeric_doc_values(FIELD_NAME)
  }

  type BinaryDocValues = R::BinaryDocValues;
  fn get_binary_doc_values(&self, _field: &str) -> Result<Option<Self::BinaryDocValues>> {
    self.ensure_open()?;
    self.input.get_binary_doc_values(FIELD_NAME)
  }

  type SortedDocValues = R::SortedDocValues;
  fn get_sorted_doc_values(&self, _field: &str) -> Result<Option<Self::SortedDocValues>> {
    self.ensure_open()?;
    self.input.get_sorted_doc_values(FIELD_NAME)
  }

  type NormNumericDocValues = R::NormNumericDocValues;
  fn get_norm_values(&self, _field: &str) -> Result<Option<Self::NormNumericDocValues>> {
    self.ensure_open()?;
    self.input.get_norm_values(FIELD_NAME)
  }

  type CacheHelper = R::CacheHelper;
  fn get_core_cache_helper(&self) -> Result<Option<Self::CacheHelper>> {
    Ok(None)
  }

  type Bits = R::Bits;
  fn get_live_docs(&self) -> Result<Option<Self::Bits>> {
    self.ensure_open()?;
    self.input.get_live_docs()
  }

  type PointValues = R::PointValues;
  fn get_point_values(&self, field: &str) -> Result<Option<Self::PointValues>> {
    self.input.get_point_values(field)
  }

  type FloatVectorValues = R::FloatVectorValues;
  fn get_float_vector_values(&self, field: &str) -> Result<Option<Self::FloatVectorValues>> {
    self.input.get_float_vector_values(field)
  }

  type ByteVectorValues = R::ByteVectorValues;
  fn get_byte_vector_values(&self, field: &str) -> Result<Option<Self::ByteVectorValues>> {
    self.input.get_byte_vector_values(field)
  }

  fn search_nearest_vectors_f32<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<f32>>,
  {
    self
      .input
      .search_nearest_vectors_f32(field, target, knn_collector, accept_docs)
  }

  fn search_nearest_vectors_u8<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<u8>>,
  {
    self
      .input
      .search_nearest_vectors_u8(field, target, knn_collector, accept_docs)
  }

  type SortedNumericDocValues = R::SortedNumericDocValues;
  fn get_sorted_numeric_doc_values(
    &self,
    field: &str,
  ) -> Result<Option<Self::SortedNumericDocValues>> {
    self.ensure_open()?;
    self.input.get_sorted_numeric_doc_values(field)
  }

  type SortedSetDocValues = R::SortedSetDocValues;
  fn get_sorted_set_doc_values(&self, field: &str) -> Result<Option<Self::SortedSetDocValues>> {
    self.ensure_open()?;
    self.input.get_sorted_set_doc_values(field)
  }

  type DocValuesSkipper = R::DocValuesSkipper;
  fn get_doc_values_skipper(&self, field: &str) -> Result<Option<Self::DocValuesSkipper>> {
    self.ensure_open()?;
    self.input.get_doc_values_skipper(field)
  }

  fn get_metadata(&self) -> Result<&LeafMetaData> {
    self.ensure_open()?;
    self.input.get_metadata()
  }

  fn check_integrity(&self) -> Result<()> {
    self.ensure_open()?;
    self.input.check_integrity()
  }
}

impl<R: LeafReader> IndexReader for DelegatingLeafReader<R> {
  type ContextKind = LeafReaderContextKind;

  type ReaderCacheHelper = R::ReaderCacheHelper;
  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    Ok(None)
  }

  type TermVectors = R::TermVectors;
  fn term_vectors(&self) -> Result<Self::TermVectors> {
    self.ensure_open()?;
    self.input.term_vectors()
  }

  fn num_docs(&self) -> Result<i32> {
    // Don't call ensure_open here as it could affect performance.
    self.input.num_docs()
  }

  fn max_doc(&self) -> Result<i32> {
    // Don't call ensure_open here as it could affect performance.
    self.input.max_doc()
  }

  type StoredFields = R::StoredFields;
  fn stored_fields(&self) -> Result<Self::StoredFields> {
    self.ensure_open()?;
    self.input.stored_fields()
  }

  fn do_close(&self) -> Result<()> {
    self.input.close()
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    LeafReader::doc_freq(self, term)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    LeafReader::get_total_term_freq(self, term)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    LeafReader::get_sum_doc_freq(self, field)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    LeafReader::get_doc_count(self, field)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    LeafReader::get_sum_total_term_freq(self, field)
  }

  fn index_base(&self) -> &IndexReaderBase {
    &self.base
  }
}

impl<R: LeafReader> Display for DelegatingLeafReader<R> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(f, "FilterLeafReader({})", self.input)
  }
}

impl<TS: TokenStream<Attrs = Attributes>, H: WeightedSpanTermExtractorBase>
  WeightedSpanTermExtractor<TS, H>
{
  /// Returns a map of [`WeightedSpanTerm`] values from the query that caused the hit
  /// and the token stream of the text to be highlighted.
  /// Returns an error if a low-level I/O operation fails.
  pub fn get_weighted_span_terms<I: HighlighterStream<Stream = TS>>(
    &mut self,
    query: &Query,
    boost: f32,
    token_stream: I,
  ) -> Result<HashMap<String, WeightedSpanTerm>> {
    self.get_weighted_span_terms_for_field(query, boost, token_stream, None)
  }

  /// Returns a map of [`WeightedSpanTerm`] values from the query that caused the hit
  /// and the token stream of the text to be highlighted. `field_name` restricts
  /// the terms used for highlighting. Returns an error on low-level I/O failure.
  pub fn get_weighted_span_terms_for_field<I: HighlighterStream<Stream = TS>>(
    &mut self,
    query: &Query,
    boost: f32,
    token_stream: I,
    field_name: Option<&str>,
  ) -> Result<HashMap<String, WeightedSpanTerm>> {
    self.field_name = field_name.map(str::to_owned);
    let mut terms = PositionCheckingMap::default();
    let input = token_stream.into_highlighter_input();
    self.token_stream = Some(TokenStreamEnum2::A(input.stream));
    self.term_vector_reader = input.term_vector_reader;
    let result = catch_unwind(AssertUnwindSafe(|| {
      H::extract(self, query, boost, &mut terms)
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| self.internal_reader.close()));
    IOUtils::finally_caught_result(result, close_result)?;
    Ok(terms.0)
  }

  /// Returns a map of [`WeightedSpanTerm`] values from the query that caused the hit
  /// and the token stream of the text to be highlighted. Uses `reader` to compute
  /// approximate TF-IDF scores for gradient highlighting.
  ///
  /// `field_name` restricts the terms used. If no field name is supplied, the
  /// document frequency is zero. Returns an error on low-level I/O failure.
  pub fn get_weighted_span_terms_with_scores<R: IndexReader, I: HighlighterStream<Stream = TS>>(
    &mut self,
    query: &Query,
    boost: f32,
    token_stream: I,
    field_name: Option<&str>,
    reader: &R,
  ) -> Result<HashMap<String, WeightedSpanTerm>> {
    self.field_name = field_name.map(str::to_owned);
    let input = token_stream.into_highlighter_input();
    self.token_stream = Some(TokenStreamEnum2::A(input.stream));
    self.term_vector_reader = input.term_vector_reader;

    let mut terms = PositionCheckingMap::default();
    H::extract(self, query, boost, &mut terms)?;
    let total_num_docs = reader.max_doc()?;
    let weighted_terms = terms.0.values_mut();
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      for weighted_span_term in weighted_terms {
        let doc_freq = match field_name {
          Some(field) => reader.doc_freq(&Term::from_text(field, weighted_span_term.get_term()))?,
          None => 0,
        };
        // IDF algorithm from ClassicSimilarity.
        let idf =
          ((f64::from(total_num_docs) / f64::from(doc_freq.wrapping_add(1))).ln() + 1.0) as f32;
        weighted_span_term.weight *= idf;
      }
      Ok(())
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| self.internal_reader.close()));
    IOUtils::finally_caught_result(result, close_result)?;
    Ok(terms.0)
  }

  pub fn collect_span_query_fields<'a>(
    &'a self,
    span_query: &'a SpanQueryEnum,
    field_names: &mut HashSet<&'a str>,
  ) {
    match span_query {
      SpanQueryEnum::FieldMasking(q) => {
        H::collect_span_query_fields(self, q.get_masked_query(), field_names)
      },
      SpanQueryEnum::First(q) => H::collect_span_query_fields(self, q.get_match(), field_names),
      SpanQueryEnum::Near(q) => {
        for clause in q.get_clauses() {
          H::collect_span_query_fields(self, clause, field_names);
        }
      },
      SpanQueryEnum::Not(q) => H::collect_span_query_fields(self, q.get_include(), field_names),
      SpanQueryEnum::Or(q) => {
        for clause in q.get_clauses() {
          H::collect_span_query_fields(self, clause, field_names);
        }
      },
      _ => {
        if let Some(field) = span_query.get_field() {
          field_names.insert(field);
        }
      },
    }
  }

  pub fn must_rewrite_query(&self, span_query: &SpanQueryEnum) -> bool {
    if !self.expand_multi_term_query {
      return false; // Leave wrapped multi-term queries unexpanded.
    }
    match span_query {
      SpanQueryEnum::FieldMasking(q) => H::must_rewrite_query(self, q.get_masked_query()),
      SpanQueryEnum::First(q) => H::must_rewrite_query(self, q.get_match()),
      SpanQueryEnum::Near(q) => {
        for clause in q.get_clauses() {
          if H::must_rewrite_query(self, clause) {
            return true;
          }
        }
        false
      },
      SpanQueryEnum::Not(q) => {
        H::must_rewrite_query(self, q.get_include()) || H::must_rewrite_query(self, q.get_exclude())
      },
      SpanQueryEnum::Or(q) => {
        for clause in q.get_clauses() {
          if H::must_rewrite_query(self, clause) {
            return true;
          }
        }
        false
      },
      SpanQueryEnum::Term(_) => false,
      _ => true,
    }
  }
}

/// If position-sensitive and insensitive versions of the same term are
/// added, the position-insensitive one wins.
#[derive(Default)]
pub struct PositionCheckingMap(HashMap<String, WeightedSpanTerm>);

impl PositionCheckingMap {
  pub fn put_all(&mut self, terms: HashMap<String, WeightedSpanTerm>) {
    for (key, value) in terms {
      self.put(key, value);
    }
  }

  pub fn put(&mut self, key: String, new_term: WeightedSpanTerm) -> Option<WeightedSpanTerm> {
    match self.0.entry(key) {
      Entry::Occupied(mut entry) => {
        let prev_term = std::mem::replace(entry.get_mut(), new_term);
        if !prev_term.position_sensitive {
          entry.get_mut().position_sensitive = false;
        }
        Some(prev_term)
      },
      Entry::Vacant(entry) => {
        entry.insert(new_term);
        None
      },
    }
  }
}

impl<TS: TokenStream<Attrs = Attributes>, H: WeightedSpanTermExtractorBase>
  WeightedSpanTermExtractor<TS, H>
{
  pub fn get_expand_multi_term_query(&self) -> bool {
    self.expand_multi_term_query
  }

  pub fn set_expand_multi_term_query(&mut self, expand_multi_term_query: bool) {
    self.expand_multi_term_query = expand_multi_term_query;
  }

  pub fn is_use_payloads(&self) -> bool {
    self.use_payloads
  }

  pub fn set_use_payloads(&mut self, use_payloads: bool) {
    self.use_payloads = use_payloads;
  }

  pub fn is_cached_token_stream(&self) -> bool {
    self.cached_token_stream
  }

  /// Returns the stream, possibly wrapped in a [`CachingTokenFilter`]. Call
  /// [`get_weighted_span_terms`](Self::get_weighted_span_terms) or one of its
  /// variants first to set the stream. Transfers ownership so the
  /// caller can continue using the stream after the extractor is dropped.
  pub fn get_token_stream(self) -> Result<ExtractorStream<TS>> {
    self
      .token_stream
      .ok_or_else(|| LuceneError::illegal_state("call get_weighted_span_terms first"))
  }

  /// By default, streams other than [`CachingTokenFilter`] are wrapped in one
  /// for efficient resets. Pass `false` to avoid wrapping another caching
  /// implementation. The setting has no effect for recognized term-vector
  /// streams, since they already reset efficiently.
  pub fn set_wrap_if_not_caching_token_filter(&mut self, wrap: bool) {
    self.wrap_to_caching = wrap;
  }

  /// Character threshold for analysis. This does not apply to term-vector
  /// streams that supply both offsets and positions.
  pub(crate) fn set_max_doc_chars_to_analyze(&mut self, max_doc_chars_to_analyze: i32) {
    self.max_doc_chars_to_analyze = max_doc_chars_to_analyze;
  }
}

impl<TS: TokenStream<Attrs = Attributes>> Default for WeightedSpanTermExtractor<TS> {
  fn default() -> Self {
    Self::new()
  }
}
