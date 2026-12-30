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
use super::highlighter_input::{HighlighterInput, HighlighterStream};
use super::offset_limit_token_filter::OffsetLimitTokenFilter;
use super::scorer::Scorer;
use super::text_fragment::TextFragment;
use super::weighted_span_term::WeightedSpanTerm;
use super::weighted_span_term_extractor::{
  WeightedSpanTermExtractor, WeightedSpanTermExtractorBase, WeightedSpanTermExtractorDefaults,
};
use crate::core::analysis::caching_token_filter::CachingTokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamEnum2};
use crate::core::index::dummy::dummy_index_reader::DummyIndexReader;
use crate::core::index::index_reader::IndexReader;
use crate::core::search::query::{IntoQuery, Query};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::{HashMap, HashSet};

/// Implement this trait to supply a custom term extractor at initialization.
pub trait QueryScorerBase {
  type Extractor: WeightedSpanTermExtractorBase;

  fn new_term_extractor<TS: TokenStream<Attrs = Attributes>>(
    &self,
    default_field: Option<&str>,
  ) -> WeightedSpanTermExtractor<TS, Self::Extractor>;
}

pub struct QueryScorerDefaults;

/// A [`Scorer`] that scores fragments by the number of unique query terms found.
/// It converts suitable [`Query`] values to [span queries](crate::queries::span::span_query::SpanQuery)
/// to try to score only the terms that contributed to the document's match.
pub struct QueryScorer<R = DummyIndexReader, H = QueryScorerDefaults> {
  hook: H,
  total_score: f32,
  found_terms: Option<HashSet<String>>,
  field_weighted_span_terms: Option<HashMap<String, WeightedSpanTerm>>,
  max_term_weight: f32,
  position: Option<i32>,
  default_field: Option<String>,
  expand_multi_term_query: bool,
  query: Option<Query>,
  field: Option<String>,
  reader: Option<R>,
  skip_init_extractor: bool,
  wrap_to_caching: bool,
  max_chars_to_analyze: i32,
  use_payloads: bool,
}

impl QueryScorer {
  /// Uses the query for highlighting.
  pub fn new<Q: IntoQuery>(query: Q) -> Self {
    Self::init_query(
      query.into_query(),
      None,
      None,
      None,
      true,
      QueryScorerDefaults,
    )
  }

  /// Highlights terms from `query` in `field`. Pass `None` to ignore field names.
  pub fn with_field<Q: IntoQuery>(query: Q, field: Option<&str>) -> Self {
    Self::init_query(
      query.into_query(),
      field,
      None,
      None,
      true,
      QueryScorerDefaults,
    )
  }
}

impl<R: IndexReader> QueryScorer<R> {
  /// Highlights terms from `query` in `field` using the supplied [`IndexReader`] for
  /// approximate TF-IDF scoring. With `field` set to `None`, extraction
  /// accepts all fields and uses zero for each term's document frequency.
  pub fn with_reader<Q: IntoQuery>(query: Q, reader: R, field: Option<&str>) -> Self {
    Self::init_query(
      query.into_query(),
      field,
      Some(reader),
      None,
      true,
      QueryScorerDefaults,
    )
  }

  /// Highlights terms from `query` in `field` using the supplied [`IndexReader`] for
  /// approximate TF-IDF scoring. Pass `None` for `field` to ignore field names and
  /// use a document frequency of zero. `default_field` applies to unqualified queries.
  pub fn with_reader_and_default_field<Q: IntoQuery>(
    query: Q,
    reader: R,
    field: Option<&str>,
    default_field: Option<&str>,
  ) -> Self {
    Self::init_query(
      query.into_query(),
      field,
      Some(reader),
      default_field,
      true,
      QueryScorerDefaults,
    )
  }
}

impl QueryScorer {
  /// The default field is used for queries with no field name specified.
  pub fn with_default_field<Q: IntoQuery>(
    query: Q,
    field: Option<&str>,
    default_field: Option<&str>,
  ) -> Self {
    Self::init_query(
      query.into_query(),
      field,
      None,
      default_field,
      true,
      QueryScorerDefaults,
    )
  }

  /// Uses a collection of precomputed [`WeightedSpanTerm`] values.
  pub fn from_weighted_terms<I: IntoIterator<Item = WeightedSpanTerm>>(weighted_terms: I) -> Self {
    let weighted_terms = weighted_terms.into_iter();
    let mut field_weighted_span_terms: HashMap<String, WeightedSpanTerm> =
      HashMap::with_capacity(weighted_terms.size_hint().0);
    let mut max_term_weight = 0.0;
    for weighted_term in weighted_terms {
      let existing_term = field_weighted_span_terms.get(weighted_term.get_term());
      if existing_term.is_none_or(|existing| existing.get_weight() < weighted_term.get_weight()) {
        // If a term is defined more than once, always use the highest scoring weight.
        let weight = weighted_term.get_weight();
        field_weighted_span_terms.insert(weighted_term.get_term().to_owned(), weighted_term);
        max_term_weight = CoreHelper::max_f32(max_term_weight, weight);
      }
    }
    Self {
      hook: QueryScorerDefaults,
      total_score: 0.0,
      found_terms: None,
      field_weighted_span_terms: Some(field_weighted_span_terms),
      max_term_weight,
      position: None,
      default_field: None,
      expand_multi_term_query: true,
      query: None,
      field: None,
      reader: None,
      skip_init_extractor: true,
      wrap_to_caching: true,
      max_chars_to_analyze: 0,
      use_payloads: false,
    }
  }
}

impl<R: IndexReader, H: QueryScorerBase> QueryScorer<R, H> {
  /// Returns the score of the current fragment. See [`Scorer::get_fragment_score`].
  pub fn get_fragment_score(&self) -> f32 {
    self.total_score
  }

  /// The highest term weight supplied to [`from_weighted_terms`](QueryScorer::from_weighted_terms),
  /// useful as the top of a [`GradientFormatter`](super::gradient_formatter::GradientFormatter)
  /// color scale.
  pub fn get_max_term_weight(&self) -> f32 {
    self.max_term_weight
  }

  /// Scores the current token. See [`Scorer::get_token_score`].
  pub fn get_token_score(&mut self, attributes: &mut Attributes) -> Result<f32> {
    let position = self
      .position
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("init must be called before scoring a token"))?;
    *position = position.wrapping_add(attributes.get_position_increment()?);
    let (length, buffer) = attributes.char_term_buffer()?;
    let term_text: String = buffer[..length].iter().collect();

    let terms = self
      .field_weighted_span_terms
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("weighted span terms have not been initialized"))?;
    let Some(weighted_span_term) = terms.get(&term_text) else {
      return Ok(0.0);
    };
    if weighted_span_term.position_sensitive && !weighted_span_term.check_position(*position) {
      return Ok(0.0);
    }
    let score = weighted_span_term.get_weight();

    // Found a query term. Is this its first occurrence in this fragment?
    let found_terms = self.found_terms.as_mut().ok_or_else(|| {
      LuceneError::illegal_state("start_fragment must be called before scoring a query term")
    })?;
    if found_terms.insert(term_text) {
      self.total_score += score;
    }
    Ok(score)
  }

  /// Initializes scoring and returns the stream to use. See [`Scorer::init`].
  pub fn init<TS: HighlighterStream>(
    &mut self,
    token_stream: TS,
  ) -> Result<<Self as Scorer>::Stream<TS::Stream>> {
    let mut input = token_stream.into_highlighter_input();
    self.position = Some(-1);
    let attributes = input.stream.get_attribute_source_mut();
    attributes.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    attributes.ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
    if !self.skip_init_extractor {
      if let Some(terms) = &mut self.field_weighted_span_terms {
        terms.clear();
      }
      return self.init_extractor(input);
    }
    Ok(TokenStreamEnum2::A(input.stream))
  }

  /// Retrieves the [`WeightedSpanTerm`] for `token`, or `None` if it is absent.
  /// Use this to pass span information to a [`Fragmenter`](super::fragmenter::Fragmenter).
  /// Query-based scorers require initialization before the first lookup.
  pub fn get_weighted_span_term(&self, token: &str) -> Result<Option<&WeightedSpanTerm>> {
    let terms = self
      .field_weighted_span_terms
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("weighted span terms have not been initialized"))?;
    Ok(terms.get(token))
  }

  /// Initializes the query and the hook for [`QueryScorerBase::new_term_extractor`].
  pub fn init_query(
    query: Query,
    field: Option<&str>,
    reader: Option<R>,
    default_field: Option<&str>,
    expand_multi_term_query: bool,
    hook: H,
  ) -> Self {
    Self {
      hook,
      default_field: default_field.map(str::to_owned),
      reader,
      expand_multi_term_query,
      query: Some(query),
      field: field.map(str::to_owned),
      total_score: 0.0,
      found_terms: None,
      field_weighted_span_terms: None,
      max_term_weight: 0.0,
      position: None,
      skip_init_extractor: false,
      wrap_to_caching: true,
      max_chars_to_analyze: 0,
      use_payloads: false,
    }
  }

  fn init_extractor<TS: TokenStream<Attrs = Attributes>>(
    &mut self,
    token_stream: HighlighterInput<TS>,
  ) -> Result<<Self as Scorer>::Stream<TS>> {
    let mut qse = self.hook.new_term_extractor(self.default_field.as_deref());
    qse.set_max_doc_chars_to_analyze(self.max_chars_to_analyze);
    qse.set_expand_multi_term_query(self.expand_multi_term_query);
    qse.set_wrap_if_not_caching_token_filter(self.wrap_to_caching);
    qse.set_use_payloads(self.use_payloads);
    let query = self
      .query
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("missing query for term extraction"))?;
    let field = self.field.as_deref();
    self.field_weighted_span_terms = Some(match &self.reader {
      None => qse.get_weighted_span_terms_for_field(query, 1.0, token_stream, field)?,
      Some(reader) => {
        qse.get_weighted_span_terms_with_scores(query, 1.0, token_stream, field, reader)?
      },
    });
    if qse.is_cached_token_stream() {
      let TokenStreamEnum2::B(stream) = qse.get_token_stream()? else {
        return Err(LuceneError::illegal_state("expected a cached token stream"));
      };
      return Ok(TokenStreamEnum2::B(stream));
    }
    let TokenStreamEnum2::A(stream) = qse.get_token_stream()? else {
      return Err(LuceneError::illegal_state(
        "expected the original token stream",
      ));
    };
    Ok(TokenStreamEnum2::A(stream))
  }
}

impl QueryScorerBase for QueryScorerDefaults {
  type Extractor = WeightedSpanTermExtractorDefaults;

  fn new_term_extractor<TS: TokenStream<Attrs = Attributes>>(
    &self,
    default_field: Option<&str>,
  ) -> WeightedSpanTermExtractor<TS> {
    WeightedSpanTermExtractor::with_default_field(default_field)
  }
}

impl<R: IndexReader, H: QueryScorerBase> QueryScorer<R, H> {
  /// Starts scoring a new fragment. See [`Scorer::start_fragment`].
  pub fn start_fragment(&mut self, _new_fragment: &TextFragment<&str>) {
    self.found_terms = Some(HashSet::new());
    self.total_score = 0.0;
  }

  /// Whether multi-term queries should be expanded.
  pub fn is_expand_multi_term_query(&self) -> bool {
    self.expand_multi_term_query
  }

  /// Pass `true` to expand multi-term queries against the [`IndexReader`] of a
  /// [`MemoryIndex`](crate::memory::index::memory::memory_index::MemoryIndex).
  pub fn set_expand_multi_term_query(&mut self, expand_multi_term_query: bool) {
    self.expand_multi_term_query = expand_multi_term_query;
  }

  /// Whether to capture payloads at each position in a memory index so queries
  /// can access them. This setting does not affect term-vector streams, which
  /// support payloads only when the vector has them.
  pub fn is_use_payloads(&self) -> bool {
    self.use_payloads
  }

  pub fn set_use_payloads(&mut self, use_payloads: bool) {
    self.use_payloads = use_payloads;
  }

  /// By default, streams other than [`CachingTokenFilter`] are wrapped in one to
  /// allow efficient resets. Pass `false` if a different caching stream is already
  /// in use and should remain unwrapped. Recognized term-vector streams are
  /// never wrapped.
  pub fn set_wrap_if_not_caching_token_filter(&mut self, wrap: bool) {
    self.wrap_to_caching = wrap;
  }

  pub fn set_max_doc_chars_to_analyze(&mut self, max_doc_chars_to_analyze: i32) {
    self.max_chars_to_analyze = max_doc_chars_to_analyze;
  }
}

impl<R: IndexReader, H: QueryScorerBase> Scorer for QueryScorer<R, H> {
  type Stream<TS: TokenStream<Attrs = Attributes>> =
    TokenStreamEnum2<TS, CachingTokenFilter<OffsetLimitTokenFilter<TS>>>;

  fn init<TS: TokenStream<Attrs = Attributes>>(
    &mut self,
    token_stream: TS,
  ) -> Result<(Option<TS>, Self::Stream<TS>)> {
    self.init(token_stream).map(|stream| (None, stream))
  }

  fn init_with_input<TS: TokenStream<Attrs = Attributes>>(
    &mut self,
    input: HighlighterInput<TS>,
  ) -> Result<(Option<TS>, Self::Stream<TS>)> {
    self.init(input).map(|stream| (None, stream))
  }

  fn start_fragment(&mut self, new_fragment: &TextFragment<&str>) {
    self.start_fragment(new_fragment);
  }

  fn get_token_score(&mut self, attributes: &mut Attributes) -> Result<f32> {
    self.get_token_score(attributes)
  }

  fn get_fragment_score(&self) -> f32 {
    self.get_fragment_score()
  }

  fn set_max_doc_chars_to_analyze(&mut self, limit: i32) {
    self.set_max_doc_chars_to_analyze(limit);
  }
}
