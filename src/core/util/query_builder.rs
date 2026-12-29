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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::caching_token_filter::CachingTokenFilter;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::BytesRef;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::{BooleanQuery, Builder as BooleanQueryBuilder};
use crate::core::search::boost_attribute::DEFAULT_BOOST;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::multi_phrase_query::Builder as MultiPhraseQueryBuilder;
use crate::core::search::phrase_query::Builder as PhraseQueryBuilder;
use crate::core::search::query::Query;
use crate::core::search::synonym_query::Builder as SynonymQueryBuilder;
use crate::core::search::term_query::TermQuery;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::graph::graph_token_stream_finite_strings::GraphTokenStreamFiniteStrings;
use crate::core::util::io_utils::IOUtils;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Creates queries from the [`Analyzer`] chain.
///
/// ```
/// # use rlucene::core::analysis::analyzer::Analyzer;
/// # use rlucene::core::util::error::lucene_error::Result;
/// # use rlucene::core::util::query_builder::QueryBuilder;
/// # fn example(analyzer: impl Analyzer) -> Result<()> {
/// let builder = QueryBuilder::new(analyzer);
/// let a = builder.create_boolean_query("body", "just a test")?;
/// let b = builder.create_phrase_query("body", "another test")?;
/// let c = builder.create_min_should_match_query("body", "another test", 0.5)?;
/// # Ok(())
/// # }
/// ```
///
/// Query parsers can use this builder to interact with the analysis chain.
pub struct QueryBuilder<A> {
  analyzer: A,
  enable_position_increments: bool,
  enable_graph_queries: bool,
  auto_generate_multi_term_synonyms_phrase_query: bool,
}

/// Holds the bytes and boost of a query term.
pub struct TermAndBoost {
  pub term: BytesRef<Vec<u8>>,
  pub boost: f32,
}

impl TermAndBoost {
  /// Creates a term and boost with an owned copy of the term bytes.
  pub fn new(term: &BytesRef<Vec<u8>>, boost: f32) -> Result<Self> {
    Ok(Self {
      term: BytesRef::deep_copy_of(term)?,
      boost,
    })
  }

  fn from_attributes(attributes: &mut Attributes) -> Result<Self> {
    let boost = get_boost(attributes)?;
    Self::new(get_term_bytes(attributes)?, boost)
  }
}

impl<A: Analyzer> QueryBuilder<A> {
  /// Creates a query builder using the given analyzer.
  pub fn new(analyzer: A) -> Self {
    Self {
      analyzer,
      enable_position_increments: true,
      enable_graph_queries: true,
      auto_generate_multi_term_synonyms_phrase_query: false,
    }
  }

  /// Creates a boolean query from the query text using [`Occur::Should`].
  pub fn create_boolean_query(&self, field: &str, query_text: &str) -> Result<Option<Query>> {
    self.create_boolean_query_with_operator(field, query_text, Occur::Should)
  }

  /// Creates a boolean query from the query text with the given operator between tokens.
  /// The analysis can also produce a single term query.
  pub fn create_boolean_query_with_operator(
    &self,
    field: &str,
    query_text: &str,
    operator: Occur,
  ) -> Result<Option<Query>> {
    if !matches!(operator, Occur::Should | Occur::Must) {
      return Err(LuceneError::illegal_argument(
        "invalid operator: only SHOULD or MUST are allowed",
      ));
    }
    self.create_field_query(&self.analyzer, operator, field, query_text, false, 0)
  }

  /// Creates a phrase query from the query text with a slop of zero.
  pub fn create_phrase_query(&self, field: &str, query_text: &str) -> Result<Option<Query>> {
    self.create_phrase_query_with_slop(field, query_text, 0)
  }

  /// Creates a phrase query allowing the given slop between words. The analysis determines
  /// whether the result is a term, boolean, phrase or multi-phrase query.
  pub fn create_phrase_query_with_slop(
    &self,
    field: &str,
    query_text: &str,
    phrase_slop: i32,
  ) -> Result<Option<Query>> {
    self.create_field_query(
      &self.analyzer,
      Occur::Must,
      field,
      query_text,
      true,
      phrase_slop,
    )
  }

  /// Creates a query that requires the given fraction (`0..=1`) of the query terms to match.
  pub fn create_min_should_match_query(
    &self,
    field: &str,
    query_text: &str,
    fraction: f32,
  ) -> Result<Option<Query>> {
    if !(0.0..=1.0).contains(&fraction) {
      return Err(LuceneError::illegal_argument(
        "fraction should be >= 0 and <= 1",
      ));
    }

    // TODO: Should BooleanQuery equality, rewriting and scoring handle this case?
    if fraction == 1.0 {
      return self.create_boolean_query_with_operator(field, query_text, Occur::Must);
    }

    let query =
      self.create_field_query(&self.analyzer, Occur::Should, field, query_text, false, 0)?;
    if let Some(Query::Boolean(query)) = query {
      return Ok(Some(
        self
          .add_min_should_match_to_boolean(query, fraction)?
          .into(),
      ));
    }
    Ok(query)
  }

  /// Rebuilds a boolean query with a new minimum number of matching optional clauses.
  fn add_min_should_match_to_boolean(
    &self,
    query: BooleanQuery,
    fraction: f32,
  ) -> Result<BooleanQuery> {
    let mut builder = BooleanQueryBuilder::new();
    builder.set_minimum_number_should_match((fraction * query.clauses().len() as f32) as i32);
    for clause in query.clauses {
      builder.add_clause(clause)?;
    }
    Ok(builder.build())
  }

  /// Returns the analyzer used to tokenize text.
  pub fn get_analyzer(&self) -> &A {
    &self.analyzer
  }

  /// Sets the analyzer used to tokenize text.
  pub fn set_analyzer(&mut self, analyzer: A) {
    self.analyzer = analyzer;
  }

  /// Returns true if position increments are enabled.
  pub fn get_enable_position_increments(&self) -> bool {
    self.enable_position_increments
  }

  /// Enables position increments in phrase and multi-phrase queries, including gaps left by
  /// removed stopwords. Position increments are enabled by default.
  pub fn set_enable_position_increments(&mut self, enable: bool) {
    self.enable_position_increments = enable;
  }

  /// Returns true if phrase queries are generated automatically for multi-term synonyms.
  pub fn get_auto_generate_multi_term_synonyms_phrase_query(&self) -> bool {
    self.auto_generate_multi_term_synonyms_phrase_query
  }

  /// Enables automatic phrase queries for multi-term synonyms. Disabled by default.
  pub fn set_auto_generate_multi_term_synonyms_phrase_query(&mut self, enable: bool) {
    self.auto_generate_multi_term_synonyms_phrase_query = enable;
  }

  /// Creates a field query using the analyzer chain. Query parsers use this entry point to
  /// specify the default operator, whether to generate phrases, and the phrase slop.
  pub fn create_field_query<AN: Analyzer + ?Sized>(
    &self,
    analyzer: &AN,
    operator: Occur,
    field: &str,
    query_text: &str,
    quoted: bool,
    phrase_slop: i32,
  ) -> Result<Option<Query>> {
    debug_assert!(matches!(operator, Occur::Should | Occur::Must));

    // Use the analyzer to get the tokens and build a query based on the analysis chain.
    let mut source = analyzer
      .token_stream_from_text(field, query_text.into())
      .map_err(wrap_analysis_error)?;
    self.create_field_query_from_token_stream(&mut source, operator, field, quoted, phrase_slop)
  }

  /// Enables or disables graph token stream processing. Enabled by default.
  pub fn set_enable_graph_queries(&mut self, enable: bool) {
    self.enable_graph_queries = enable;
  }

  /// Returns true if graph token stream processing is enabled.
  pub fn get_enable_graph_queries(&self) -> bool {
    self.enable_graph_queries
  }

  /// Creates a field query from a token stream. The stream is closed when analysis finishes.
  pub fn create_field_query_from_token_stream<S: TokenStream<Attrs = Attributes>>(
    &self,
    source: &mut S,
    operator: Occur,
    field: &str,
    quoted: bool,
    phrase_slop: i32,
  ) -> Result<Option<Query>> {
    debug_assert!(matches!(operator, Occur::Should | Occur::Must));

    // Build an appropriate query based on the analysis chain.
    let mut stream = CachingTokenFilter::new(source);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let attributes = stream.get_attribute_source_mut();
      if !attributes.has_attribute(AttributeKey::TermToBytesRef) {
        return Ok(None);
      }
      attributes.ensure_packed_token_attributes(&[
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
      ]);

      // Phase 1: count tokens and positions, and check for synonyms and graph paths.
      let mut num_tokens = 0;
      let mut position_count = 0;
      let mut has_synonyms = false;
      let mut is_graph = false;

      stream.reset()?;
      while stream.increment_token()? {
        num_tokens += 1;
        let attributes = stream.get_attribute_source();
        let position_increment = attributes.get_position_increment()?;
        if position_increment != 0 {
          position_count += position_increment;
        } else {
          has_synonyms = true;
        }
        let position_length = attributes.get_position_length()?;
        if self.enable_graph_queries && position_length > 1 {
          is_graph = true;
        }
      }

      // Phase 2: formulate a term, boolean or phrase query based on the analysis and options.
      let query = if num_tokens == 0 {
        return Ok(None);
      } else if num_tokens == 1 {
        // Single term.
        self.analyze_term(field, &mut stream)?
      } else if is_graph {
        // A token graph can encode multiple paths. Preserve them when building either a phrase
        // or a boolean query.
        if quoted {
          self.analyze_graph_phrase(&mut stream, field, phrase_slop)?
        } else {
          self.analyze_graph_boolean(field, &mut stream, operator)?
        }
      } else if quoted && position_count > 1 {
        if has_synonyms {
          // Complex phrase with synonyms.
          self.analyze_multi_phrase(field, &mut stream, phrase_slop)?
        } else {
          // Simple phrase.
          self.analyze_phrase(field, &mut stream, phrase_slop)?
        }
      } else if position_count == 1 {
        // One position with synonyms.
        self.analyze_boolean(field, &mut stream)?
      } else {
        // Multiple positions.
        self.analyze_multi_boolean(field, &mut stream, operator)?
      };
      Ok(Some(query))
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| stream.close()));
    IOUtils::use_or_suppress_caught_result(result, close_result).map_err(wrap_analysis_error)
  }

  /// Creates a simple term query from the cached token stream.
  fn analyze_term<S: TokenStream<Attrs = Attributes>>(
    &self,
    field: &str,
    stream: &mut S,
  ) -> Result<Query> {
    stream.reset()?;
    assert!(stream.increment_token()?);
    let TermAndBoost { term, boost } =
      TermAndBoost::from_attributes(stream.get_attribute_source_mut())?;
    self.new_term_query(Term::new(field, term), boost)
  }

  /// Creates a simple boolean query from the cached token stream.
  fn analyze_boolean<S: TokenStream<Attrs = Attributes>>(
    &self,
    field: &str,
    stream: &mut S,
  ) -> Result<Query> {
    stream.reset()?;
    let mut terms = Vec::new();
    while stream.increment_token()? {
      terms.push(TermAndBoost::from_attributes(
        stream.get_attribute_source_mut(),
      )?);
    }
    self.new_synonym_query(field, terms)
  }

  fn add(
    &self,
    field: &str,
    query: &mut BooleanQueryBuilder,
    current: &mut Vec<TermAndBoost>,
    operator: Occur,
  ) -> Result<()> {
    if current.is_empty() {
      return Ok(());
    }
    let clause = if current.len() == 1 {
      let TermAndBoost { term, boost } = current
        .pop()
        .ok_or_else(|| LuceneError::illegal_state("expected one term in the current position"))?;
      self.new_term_query(Term::new(field, term), boost)?
    } else {
      self.new_synonym_query(field, current.drain(..))?
    };
    query.add(clause, operator)?;
    Ok(())
  }

  /// Creates a complex boolean query from the cached token stream.
  fn analyze_multi_boolean<S: TokenStream<Attrs = Attributes>>(
    &self,
    field: &str,
    stream: &mut S,
    operator: Occur,
  ) -> Result<Query> {
    let mut query = self.new_boolean_query();
    let mut current = Vec::new();
    stream.reset()?;
    while stream.increment_token()? {
      let attributes = stream.get_attribute_source_mut();
      if attributes.get_position_increment()? != 0 {
        self.add(field, &mut query, &mut current, operator)?;
      }
      current.push(TermAndBoost::from_attributes(attributes)?);
    }
    self.add(field, &mut query, &mut current, operator)?;
    Ok(query.build().into())
  }

  /// Creates a simple phrase query from the cached token stream.
  fn analyze_phrase<S: TokenStream<Attrs = Attributes>>(
    &self,
    field: &str,
    stream: &mut S,
    slop: i32,
  ) -> Result<Query> {
    let mut builder = PhraseQueryBuilder::new();
    builder.set_slop(
      usize::try_from(slop).map_err(|_| LuceneError::illegal_argument("slop must be >= 0"))?,
    );
    let mut position = -1;
    let mut phrase_boost = DEFAULT_BOOST;
    stream.reset()?;
    while stream.increment_token()? {
      let attributes = stream.get_attribute_source_mut();
      if self.enable_position_increments {
        position += attributes.get_position_increment()?;
      } else {
        position += 1;
      }
      let term = Term::new(field, BytesRef::deep_copy_of(get_term_bytes(attributes)?)?);
      builder.add(
        term,
        usize::try_from(position)
          .map_err(|_| LuceneError::illegal_argument("positions must be >= 0"))?,
      )?;
      phrase_boost *= get_boost(attributes)?;
    }
    let query = builder.build()?;
    if phrase_boost == DEFAULT_BOOST {
      return Ok(query.into());
    }
    Ok(BoostQuery::new(query, phrase_boost)?.into())
  }

  /// Creates a complex phrase query from the cached token stream.
  fn analyze_multi_phrase<S: TokenStream<Attrs = Attributes>>(
    &self,
    field: &str,
    stream: &mut S,
    slop: i32,
  ) -> Result<Query> {
    let mut builder = self.new_multi_phrase_query_builder();
    builder.set_slop(slop)?;
    let mut position = -1;
    let mut multi_terms = Vec::new();
    stream.reset()?;
    while stream.increment_token()? {
      let attributes = stream.get_attribute_source_mut();
      let position_increment = attributes.get_position_increment()?;
      if position_increment > 0 && !multi_terms.is_empty() {
        if self.enable_position_increments {
          builder.add_terms_with_position(multi_terms.drain(..), position)?;
        } else {
          builder.add_terms(multi_terms.drain(..))?;
        }
      }
      position += position_increment;
      multi_terms.push(Term::new(
        field,
        BytesRef::deep_copy_of(get_term_bytes(attributes)?)?,
      ));
    }
    if self.enable_position_increments {
      builder.add_terms_with_position(multi_terms, position)?;
    } else {
      builder.add_terms(multi_terms)?;
    }
    Ok(builder.build().into())
  }

  /// Creates a boolean query from a graph token stream. The articulation points are visited in
  /// order and their queries are combined in the resulting boolean query.
  pub(crate) fn analyze_graph_boolean<S: TokenStream<Attrs = Attributes> + ?Sized>(
    &self,
    field: &str,
    source: &mut S,
    operator: Occur,
  ) -> Result<Query> {
    source.reset()?;
    let mut graph = GraphTokenStreamFiniteStrings::new(source)?;
    let mut builder = BooleanQueryBuilder::new();
    let articulation_points = graph.articulation_points()?;
    let mut last_state = 0;
    for end in articulation_points.into_iter().chain([-1]) {
      let start = last_state;
      last_state = end;
      let positional_query = if graph.has_side_path(start)? {
        let side_paths = graph.get_finite_strings_with_start_end(start, end)?;
        let queries = side_paths.map(|side_path| {
          self
            .create_field_query_from_token_stream(
              &mut side_path?,
              Occur::Must,
              field,
              self.get_auto_generate_multi_term_synonyms_phrase_query(),
              0,
            )?
            .ok_or_else(|| LuceneError::illegal_state("graph side path returned no query"))
        });
        self.new_graph_synonym_query(queries)?
      } else {
        let mut terms = graph
          .get_terms(start)?
          .into_iter()
          .map(TermAndBoost::from_attributes)
          .collect::<Result<Vec<_>>>()?;
        debug_assert!(!terms.is_empty());
        if terms.len() == 1 {
          let TermAndBoost { term, boost } = terms
            .pop()
            .ok_or_else(|| LuceneError::illegal_state("expected one term at this state"))?;
          self.new_term_query(Term::new(field, term), boost)?
        } else {
          self.new_synonym_query(field, terms)?
        }
      };
      builder.add(positional_query, operator)?;
    }
    Ok(builder.build().into())
  }

  /// Creates a graph phrase query from the token stream.
  pub(crate) fn analyze_graph_phrase<S: TokenStream<Attrs = Attributes> + ?Sized>(
    &self,
    source: &mut S,
    field: &str,
    phrase_slop: i32,
  ) -> Result<Query> {
    source.reset()?;
    let graph = GraphTokenStreamFiniteStrings::new(source)?;

    // Extract all finite strings from the graph and combine their phrase queries, with slop.
    let mut builder = BooleanQueryBuilder::new();
    for path in graph.get_finite_strings()? {
      if let Some(query) = self.create_field_query_from_token_stream(
        &mut path?,
        Occur::Must,
        field,
        true,
        phrase_slop,
      )? {
        builder.add(query, Occur::Should)?;
      }
    }
    Ok(builder.build().into())
  }

  /// Builds a new boolean query builder.
  fn new_boolean_query(&self) -> BooleanQueryBuilder {
    BooleanQueryBuilder::new()
  }

  /// Builds a new synonym query.
  fn new_synonym_query<I: IntoIterator<Item = TermAndBoost>>(
    &self,
    field: &str,
    terms: I,
  ) -> Result<Query> {
    let mut builder = SynonymQueryBuilder::new(field);
    for term in terms {
      builder.add_bytes_with_boost(term.term, term.boost)?;
    }
    Ok(builder.build().into())
  }

  /// Builds a graph query for multi-term synonyms.
  fn new_graph_synonym_query<I: Iterator<Item = Result<Query>>>(
    &self,
    queries: I,
  ) -> Result<Query> {
    let mut builder = BooleanQueryBuilder::new();
    for query in queries {
      builder.add(query?, Occur::Should)?;
    }
    let mut query = builder.build();
    if query.clauses().len() == 1 {
      return Ok(
        query
          .clauses
          .pop()
          .ok_or_else(|| LuceneError::illegal_state("expected one synonym alternative"))?
          .take_query(),
      );
    }
    Ok(query.into())
  }

  /// Builds a new term query with the given boost.
  fn new_term_query(&self, term: Term, boost: f32) -> Result<Query> {
    let query = TermQuery::new(term);
    if boost == DEFAULT_BOOST {
      return Ok(query.into());
    }
    Ok(BoostQuery::new(query, boost)?.into())
  }

  /// Builds a new multi-phrase query builder.
  fn new_multi_phrase_query_builder(&self) -> MultiPhraseQueryBuilder {
    MultiPhraseQueryBuilder::new()
  }
}

fn get_term_bytes(attributes: &mut Attributes) -> Result<&BytesRef<Vec<u8>>> {
  attributes
    .get_bytes_ref()?
    .ok_or_else(|| LuceneError::illegal_state("token has no term bytes"))
}

fn get_boost(attributes: &Attributes) -> Result<f32> {
  if attributes.has_attribute(AttributeKey::Boost) {
    attributes.get_boost()
  } else {
    Ok(DEFAULT_BOOST)
  }
}

fn wrap_analysis_error(error: LuceneError) -> LuceneError {
  if error.is_io_error() {
    let mut wrapped = LuceneError::illegal_state("Error analyzing query text");
    wrapped.add_suppressed(error);
    wrapped
  } else {
    error
  }
}
