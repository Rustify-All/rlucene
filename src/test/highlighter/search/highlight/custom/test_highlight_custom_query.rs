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
//! Tests the extensibility of [`WeightedSpanTermExtractor`] and [`QueryScorer`] in a user
//! defined package.

use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::dummy::dummy_index_reader::DummyIndexReader;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::term::Term;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::Query;
use crate::core::search::query::QueryBase;
use crate::core::search::query::QueryWeight;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::highlighter::search::highlight::highlighter::Highlighter;
use crate::highlighter::search::highlight::query_scorer::{QueryScorer, QueryScorerBase};
use crate::highlighter::search::highlight::simple_fragmenter::SimpleFragmenter;
use crate::highlighter::search::highlight::simple_html_formatter::SimpleHTMLFormatter;
use crate::highlighter::search::highlight::weighted_span_term::WeightedSpanTerm;
use crate::highlighter::search::highlight::weighted_span_term_extractor::{
  PositionCheckingMap, WeightedSpanTermExtractor, WeightedSpanTermExtractorBase,
};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_token_filter::ENGLISH_STOPSET;
use crate::test_framework::core::analysis::mock_tokenizer::SIMPLE;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::Rng;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};

#[allow(dead_code)] // for quick search
struct TestHighlightCustomQuery;

const FIELD_NAME: &str = "contents";

#[test]
fn test_highlight_custom_query() -> Result<()> {
  let mut random = random();
  let s1 = "I call our world Flatland, not because we call it so,";

  // Verify that a query against the default field results in text being
  // highlighted regardless of the field name.
  let q = HighlightCustomQuery::new(Term::from_text(FIELD_NAME, "world"));

  let expected = "I call our <B>world</B> Flatland, not because we call it so,";
  let observed = highlight_field(&mut random, q.into(), "SOME_FIELD_NAME", s1)?;
  if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
    println!("Expected: \"{expected}\nObserved: \"{observed}");
  }
  assert_eq!(
    expected, observed,
    "Query in the default field results in text for *ANY* field being highlighted"
  );

  // Verify that a query against a named field does not result in any
  // highlighting when the query field name differs from the name of the
  // field being highlighted, which in this example happens to be the default field name.
  let q = HighlightCustomQuery::new(Term::from_text("text", "world"));

  let expected = s1;
  let observed = highlight_field(&mut random, q.clone().into(), FIELD_NAME, s1)?;
  if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
    println!("Expected: \"{expected}\nObserved: \"{observed}");
  }
  assert_eq!(
    s1,
    highlight_field(&mut random, q.into(), FIELD_NAME, s1)?,
    "Query in a named field does not result in highlighting when that field isn't in the query"
  );
  Ok(())
}

#[test]
fn test_highlight_known_query() -> Result<()> {
  struct Extractor;
  impl WeightedSpanTermExtractorBase for Extractor {
    fn extract_unknown_query<TS: TokenStream<Attrs = Attributes>>(
      _owner: &mut WeightedSpanTermExtractor<TS, Self>,
      _query: &Query,
      terms: &mut PositionCheckingMap,
    ) -> Result<()> {
      terms.put("foo".to_owned(), WeightedSpanTerm::new(3.0, "foo"));
      Ok(())
    }
  }
  let mut extractor = WeightedSpanTermExtractor::with_hook(None, Extractor);
  let terms = extractor.get_weighted_span_terms(
    &TermQuery::new(Term::from_text("bar", "quux")).into(),
    3.0,
    CannedTokenStream::new(Vec::new()),
  )?;
  // No foo.
  assert_eq!(
    HashSet::from(["quux"]),
    terms.keys().map(String::as_str).collect::<HashSet<_>>()
  );
  Ok(())
}

/// Intended for use with `testHighlightingWithDefaultField()`.
fn highlight_field<R: Rng>(
  random: &mut R,
  query: Query,
  field_name: &str,
  text: &str,
) -> Result<String> {
  let mut mock_analyzer =
    MockAnalyzer::with_filter(random, SIMPLE.clone(), true, ENGLISH_STOPSET.clone());
  let analyzer_result = catch_unwind(AssertUnwindSafe(|| {
    let mut token_stream = mock_analyzer.token_stream_from_text(field_name, text.into())?;
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<String> {
      // Assuming "<B>", "</B>" used to highlight.
      let formatter = SimpleHTMLFormatter::new();
      let scorer = MyQueryScorer::new(query, field_name, FIELD_NAME);
      let mut highlighter = Highlighter::with_formatter(formatter, scorer)
        .set_text_fragmenter(SimpleFragmenter::with_fragment_size(i32::MAX));

      let rv = highlighter.get_best_fragments_with_separator(
        &mut token_stream,
        text,
        1,
        "(FIELD TEXT TRUNCATED)",
      )?;
      Ok(if rv.is_empty() { text.to_owned() } else { rv })
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| token_stream.close()));
    IOUtils::use_or_suppress_caught_result(result, close_result)
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| mock_analyzer.close()));
  IOUtils::use_or_suppress_caught_result(analyzer_result, close_result)
}

struct MyWeightedSpanTermExtractor;

impl MyWeightedSpanTermExtractor {
  fn new<TS: TokenStream<Attrs = Attributes>>() -> WeightedSpanTermExtractor<TS, Self> {
    WeightedSpanTermExtractor::with_hook(None, Self)
  }

  fn with_default_field<TS: TokenStream<Attrs = Attributes>>(
    default_field: &str,
  ) -> WeightedSpanTermExtractor<TS, Self> {
    WeightedSpanTermExtractor::with_hook(Some(default_field), Self)
  }
}

impl WeightedSpanTermExtractorBase for MyWeightedSpanTermExtractor {
  fn extract_unknown_query<TS: TokenStream<Attrs = Attributes>>(
    owner: &mut WeightedSpanTermExtractor<TS, Self>,
    query: &Query,
    terms: &mut PositionCheckingMap,
  ) -> Result<()> {
    let mut query = query;
    let mut boost = 1.0;
    while let Query::Boost(bq) = query {
      boost *= bq.get_boost();
      query = bq.get_query();
    }
    if let Query::HighlightCustom(custom) = query {
      owner.extract_weighted_terms(terms, &TermQuery::new(custom.term.clone()).into(), boost)?;
    }
    Ok(())
  }
}

struct MyQueryScorer;

impl MyQueryScorer {
  fn new(query: Query, field: &str, default_field: &str) -> QueryScorer<DummyIndexReader, Self> {
    QueryScorer::init_query(query, Some(field), None, Some(default_field), true, Self)
  }
}

impl QueryScorerBase for MyQueryScorer {
  type Extractor = MyWeightedSpanTermExtractor;

  fn new_term_extractor<TS: TokenStream<Attrs = Attributes>>(
    &self,
    default_field: Option<&str>,
  ) -> WeightedSpanTermExtractor<TS, Self::Extractor> {
    match default_field {
      None => MyWeightedSpanTermExtractor::new(),
      Some(field) => MyWeightedSpanTermExtractor::with_default_field(field),
    }
  }
}

// CustomQuery in TestHighlightCustomQuery.
#[derive(Clone, Debug)]
pub struct HighlightCustomQuery {
  id: Identity,
  term: Term,
}

impl HighlightCustomQuery {
  fn new(term: Term) -> Self {
    Self {
      id: Identity::new(),
      term,
    }
  }
}

impl HasIdentity for HighlightCustomQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for HighlightCustomQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

impl QueryBase for HighlightCustomQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = QueryWeight<IRC, SIM>;

  // Query.createWeight is unsupported until rewrite returns a primitive query.
  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    _boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Err(LuceneError::unsupported_operation(format!(
      "Query {} does not implement createWeight",
      self.to_string("")?
    )))
  }

  fn to_string(&self, field: &str) -> Result<String> {
    TermQuery::new(self.term.clone()).to_string(field)
  }

  fn rewrite<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(Some(TermQuery::new(self.term.clone()).into()))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.consume_terms(self.into(), std::slice::from_ref(&self.term))
  }
}

impl Hash for HighlightCustomQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::TypeId::of::<Self>().hash(state);
    self.term.hash(state);
  }
}

impl PartialEq for HighlightCustomQuery {
  fn eq(&self, other: &Self) -> bool {
    self.term == other.term
  }
}

impl Eq for HighlightCustomQuery {}
