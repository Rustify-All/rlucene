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
use std::cell::Cell;
use std::sync::Arc;

use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{
  AnalyzerTokenStreams, NormalizeTokenStream, TokenStream,
};
use crate::core::document::document::Document;
use crate::core::document::field::Field;
use crate::core::document::field_type::FieldType;
use crate::core::index::directory_reader;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::multi_phrase_query::MultiPhraseQuery;
use crate::core::search::phrase_query::{Builder as PhraseQueryBuilder, PhraseQuery};
use crate::core::search::query::Query;
use crate::core::search::synonym_query::Builder as SynonymQueryBuilder;
use crate::core::search::term_query::TermQuery;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::queryparser::classic::ParseException;
use crate::queryparser::classic::query_parser::{QueryParser, QueryParserInput};
use crate::queryparser::classic::query_parser_base::{
  ClassicQueryParser, Operator, QueryParserBase,
};
use crate::queryparser::flexible::standard::common_query_parser_configuration::CommonQueryParserConfiguration;
use crate::test::queryparser::util::query_parser_test_base::{
  FIELD, QpTestAnalyzer, SimpleCjkTokenizer, assert_query_equals,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_bytes_analyzer::MockBytesAnalyzer;
use crate::test_framework::core::analysis::mock_lower_case_filter::MockLowerCaseFilter;
use crate::test_framework::core::analysis::mock_synonym_analyzer::MockSynonymAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE, WHITESPACE};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{new_directory_shared, random};

struct QPTestParser {
  parser: QueryParser,
}

impl QPTestParser {
  fn new(field: &str, analyzer: MockAnalyzer) -> Self {
    Self {
      parser: QueryParser::new(field, analyzer),
    }
  }
}

impl ClassicQueryParser for QPTestParser {
  type Input<'a> = QueryParserInput<'a>;

  fn base(&self) -> &QueryParserBase {
    self.parser.base()
  }

  fn re_init<'a>(&self, query: &'a str) -> Self::Input<'a> {
    self.parser.re_init(query)
  }

  fn top_level_query(
    &self,
    field: Option<&str>,
    input: &mut Self::Input<'_>,
  ) -> Result<Option<Query>> {
    input.top_level_query(self, field)
  }

  fn get_fuzzy_query(
    &self,
    _field: Option<&str>,
    _term: &str,
    _min_similarity: f32,
  ) -> Result<Option<Query>> {
    Err(ParseException::new("Fuzzy queries not allowed", 0).into())
  }

  fn get_wildcard_query(&self, _field: Option<&str>, _term: &str) -> Result<Option<Query>> {
    Err(ParseException::new("Wildcard queries not allowed", 0).into())
  }
}

/// Tests the classic query parser.
pub(in crate::test::queryparser) struct TestQueryParser {
  split_on_whitespace: bool,
}

impl Default for TestQueryParser {
  fn default() -> Self {
    Self {
      split_on_whitespace: QueryParser::DEFAULT_SPLIT_ON_WHITESPACE,
    }
  }
}

impl TestQueryParser {
  pub(in crate::test::queryparser) fn get_parser(
    &self,
    analyzer: Option<Arc<dyn Analyzer>>,
  ) -> Result<QueryParser> {
    let analyzer = match analyzer {
      Some(analyzer) => AnalyzerEnum::Custom(Box::new(analyzer)),
      None => MockAnalyzer::with_automaton(&mut random(), SIMPLE.clone(), true).into(),
    };
    let mut qp = QueryParser::new(FIELD, analyzer);
    qp.base_mut()
      .set_default_operator(QueryParserBase::OR_OPERATOR);
    qp.set_split_on_whitespace(self.split_on_whitespace)?;
    Ok(qp)
  }

  fn assert_query_equals(
    &self,
    query: &str,
    analyzer: &Arc<dyn Analyzer>,
    expected: &str,
  ) -> Result<()> {
    let qp = self.get_parser(Some(Arc::clone(analyzer)))?;
    assert_query_equals(&qp, query, expected)
  }
}

#[test]
fn test_default_operator() -> Result<()> {
  let test = TestQueryParser::default();
  let mut qp = test.get_parser(Some(Arc::new(MockAnalyzer::new(&mut random()))))?;
  // Make sure OR is the default.
  assert_eq!(
    QueryParserBase::OR_OPERATOR,
    qp.base().get_default_operator()
  );
  qp.base_mut()
    .set_default_operator(QueryParserBase::AND_OPERATOR);
  assert_eq!(
    QueryParserBase::AND_OPERATOR,
    qp.base().get_default_operator()
  );
  qp.base_mut()
    .set_default_operator(QueryParserBase::OR_OPERATOR);
  assert_eq!(
    QueryParserBase::OR_OPERATOR,
    qp.base().get_default_operator()
  );
  Ok(())
}

// LUCENE-2002 guards against exposing parser initialization from a character
// stream or token manager. This placeholder has no runtime check because
// QueryParser exposes neither initialization path.
#[test]
fn test_protected_ctors() {}

#[test]
fn test_fuzzy_slope_extendability() -> Result<()> {
  struct FuzzySlopeQueryParser(QueryParser);

  impl ClassicQueryParser for FuzzySlopeQueryParser {
    type Input<'a> = QueryParserInput<'a>;

    fn base(&self) -> &QueryParserBase {
      self.0.base()
    }

    fn re_init<'a>(&self, query: &'a str) -> Self::Input<'a> {
      self.0.re_init(query)
    }

    fn top_level_query(
      &self,
      field: Option<&str>,
      input: &mut Self::Input<'_>,
    ) -> Result<Option<Query>> {
      input.top_level_query(self, field)
    }

    fn handle_bare_fuzzy(
      &self,
      field: Option<&str>,
      fuzzy_slop: &str,
      term_image: &str,
    ) -> Result<Option<Query>> {
      if let Some(fuzzy_slop) = fuzzy_slop.strip_suffix('€') {
        // Treat the number before the euro sign as the width of a range centered on the term
        // value. Fall back to the configured minimum similarity if the width cannot be parsed.
        let fms = fuzzy_slop[1..]
          .parse::<f32>()
          .unwrap_or(self.base().get_fuzzy_min_sim());
        let value = term_image
          .parse::<f32>()
          .map_err(|error| LuceneError::illegal_argument(error.to_string()))?;
        self.get_range_query(
          field,
          Some(&(value - fms / 2.0).to_string()),
          Some(&(value + fms / 2.0).to_string()),
          true,
          true,
        )
      } else {
        self.0.handle_bare_fuzzy(field, fuzzy_slop, term_image)
      }
    }
  }

  let qp = FuzzySlopeQueryParser(QueryParser::new(
    "a",
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
  ));
  assert_eq!(qp.parse("a:[11.95 TO 12.95]")?, qp.parse("12.45~1€")?);
  Ok(())
}

#[test]
fn test_fuzzy_distance_extendability() -> Result<()> {
  struct FuzzyDistanceQueryParser {
    parser: QueryParser,
    distance: fn(&str, &str) -> f32,
  }

  impl ClassicQueryParser for FuzzyDistanceQueryParser {
    type Input<'a> = QueryParserInput<'a>;

    fn base(&self) -> &QueryParserBase {
      self.parser.base()
    }

    fn re_init<'a>(&self, query: &'a str) -> Self::Input<'a> {
      self.parser.re_init(query)
    }

    fn top_level_query(
      &self,
      field: Option<&str>,
      input: &mut Self::Input<'_>,
    ) -> Result<Option<Query>> {
      input.top_level_query(self, field)
    }

    fn get_fuzzy_distance(&self, fuzzy_slop: &str, term: &str) -> f32 {
      (self.distance)(fuzzy_slop, term)
    }
  }

  let qp = FuzzyDistanceQueryParser {
    parser: QueryParser::new(
      "a",
      MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    ),
    // Use an alternative default minimum similarity.
    distance: |fuzzy_slop, _term| fuzzy_slop[1..].parse::<f32>().unwrap_or(1.0),
  };
  assert_eq!(qp.parse("term~")?, qp.parse("term~1")?);
  assert_eq!(qp.parse("term~XXX")?, qp.parse("term~1")?);

  let qp2 = FuzzyDistanceQueryParser {
    parser: QueryParser::new(
      "a",
      MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    ),
    // Use the term length in UTF-16 code units as the default edit distance.
    distance: |_fuzzy_slop, term| term.encode_utf16().count() as f32,
  };
  assert_eq!(qp2.parse("a~")?, qp2.parse("a~1")?);
  assert_eq!(qp2.parse("ab~")?, qp2.parse("ab~2")?);
  Ok(())
}

#[test]
fn test_star_parsing() -> Result<()> {
  struct StarParsingQueryParser {
    parser: QueryParser,
    query_type: Cell<i32>,
  }

  impl ClassicQueryParser for StarParsingQueryParser {
    type Input<'a> = QueryParserInput<'a>;

    fn base(&self) -> &QueryParserBase {
      self.parser.base()
    }

    fn re_init<'a>(&self, query: &'a str) -> Self::Input<'a> {
      self.parser.re_init(query)
    }

    fn top_level_query(
      &self,
      field: Option<&str>,
      input: &mut Self::Input<'_>,
    ) -> Result<Option<Query>> {
      input.top_level_query(self, field)
    }

    fn get_wildcard_query(&self, field: Option<&str>, term: &str) -> Result<Option<Query>> {
      // Bypass the default wildcard validation.
      let field = field.ok_or_else(|| LuceneError::illegal_state("expected a query field"))?;
      self.query_type.set(1);
      Ok(Some(TermQuery::new(Term::from_text(field, term)).into()))
    }

    fn get_prefix_query(&self, field: Option<&str>, term: &str) -> Result<Option<Query>> {
      // Bypass the default prefix validation.
      let field = field.ok_or_else(|| LuceneError::illegal_state("expected a query field"))?;
      self.query_type.set(2);
      Ok(Some(TermQuery::new(Term::from_text(field, term)).into()))
    }

    fn get_field_query(
      &self,
      field: Option<&str>,
      query_text: &str,
      quoted: bool,
    ) -> Result<Option<Query>> {
      self.query_type.set(3);
      self.parser.get_field_query(field, query_text, quoted)
    }
  }

  let qp = StarParsingQueryParser {
    parser: QueryParser::new(
      FIELD,
      MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    ),
    query_type: Cell::new(0),
  };

  let Query::Term(tq) = qp.parse("foo:zoo*")? else {
    panic!("expected a TermQuery");
  };
  assert_eq!("zoo", tq.get_term().text()?);
  assert_eq!(2, qp.query_type.get());

  let Query::Boost(bq) = qp.parse("foo:zoo*^2")? else {
    panic!("expected a BoostQuery");
  };
  let Query::Term(tq) = bq.get_query() else {
    panic!("expected a boosted TermQuery");
  };
  assert_eq!("zoo", tq.get_term().text()?);
  assert_eq!(2, qp.query_type.get());
  assert_eq!(2.0, bq.get_boost());

  let Query::Term(tq) = qp.parse("foo:*")? else {
    panic!("expected a TermQuery");
  };
  assert_eq!("*", tq.get_term().text()?);
  // A future parser might also accept this as a prefix query.
  assert_eq!(1, qp.query_type.get());

  let Query::Boost(bq) = qp.parse("foo:*^2")? else {
    panic!("expected a BoostQuery");
  };
  let Query::Term(tq) = bq.get_query() else {
    panic!("expected a boosted TermQuery");
  };
  assert_eq!("*", tq.get_term().text()?);
  assert_eq!(1, qp.query_type.get());
  assert_eq!(2.0, bq.get_boost());

  let Query::Term(tq) = qp.parse("*:foo")? else {
    panic!("expected a TermQuery");
  };
  assert_eq!("*", tq.get_term().field());
  assert_eq!("foo", tq.get_term().text()?);
  assert_eq!(3, qp.query_type.get());

  let Query::Term(tq) = qp.parse("*:*")? else {
    panic!("expected a TermQuery");
  };
  assert_eq!("*", tq.get_term().field());
  assert_eq!("*", tq.get_term().text()?);
  // This could also be handled as a prefix query in the future.
  assert_eq!(1, qp.query_type.get());

  let Query::Term(tq) = qp.parse("(*:*)")? else {
    panic!("expected a TermQuery");
  };
  assert_eq!("*", tq.get_term().field());
  assert_eq!("*", tq.get_term().text()?);
  assert_eq!(1, qp.query_type.get());
  Ok(())
}

// Wildcard queries should not be allowed.
#[test]
fn test_custom_query_parser_wildcard() {
  let qp = QPTestParser::new(
    "contents",
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
  );
  let error = qp.parse("a?t").expect_err("expected a parse error");
  assert!(matches!(error.kind(), LuceneErrorKind::Parse { .. }));
}

// Fuzzy queries should not be allowed.
#[test]
fn test_custom_query_parser_fuzzy() {
  let qp = QPTestParser::new(
    "contents",
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
  );
  let error = qp.parse("xunit~").expect_err("expected a parse error");
  assert!(matches!(error.kind(), LuceneErrorKind::Parse { .. }));
}

/// Query parser that keeps synonyms out of double-quoted text.
struct SmartQueryParser {
  parser: QueryParser,
  more_precise: MockAnalyzer,
}

impl SmartQueryParser {
  fn new() -> Self {
    // The unquoted analyzer splits on whitespace, lowercases and expands synonyms.
    let analyzer = AnalyzerEnum::Custom(Box::new(MockSynonymAnalyzer::new(&mut random())));
    Self {
      parser: QueryParser::new(FIELD, analyzer),
      // The quoted analyzer splits on whitespace and lowercases without synonyms.
      more_precise: MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), true),
    }
  }
}

impl ClassicQueryParser for SmartQueryParser {
  type Input<'a> = QueryParserInput<'a>;

  fn base(&self) -> &QueryParserBase {
    self.parser.base()
  }

  fn re_init<'a>(&self, query: &'a str) -> Self::Input<'a> {
    self.parser.re_init(query)
  }

  fn top_level_query(
    &self,
    field: Option<&str>,
    input: &mut Self::Input<'_>,
  ) -> Result<Option<Query>> {
    input.top_level_query(self, field)
  }

  fn get_field_query(
    &self,
    field: Option<&str>,
    query_text: &str,
    quoted: bool,
  ) -> Result<Option<Query>> {
    if quoted {
      let field = field.ok_or_else(|| LuceneError::illegal_state("expected a query field"))?;
      self.new_field_query(&self.more_precise, field, query_text, quoted)
    } else {
      self.parser.get_field_query(field, query_text, quoted)
    }
  }
}

#[test]
fn test_new_field_query() -> Result<()> {
  // The ordinary parser combines synonyms as alternatives without a
  // coordination factor. Here the alternatives form a SynonymQuery.
  let analyzer = AnalyzerEnum::Custom(Box::new(MockSynonymAnalyzer::new(&mut random())));
  let dumb = QueryParser::new(FIELD, analyzer);
  let mut expanded = SynonymQueryBuilder::new(FIELD);
  expanded.add_term(Term::from_text(FIELD, "dogs"))?;
  expanded.add_term(Term::from_text(FIELD, "dog"))?;
  let expanded = Query::from(expanded.build());
  assert_eq!(expanded, dumb.parse("\"dogs\"")?);
  // The phrase operator makes no difference to the expansion.
  assert_eq!(expanded, dumb.parse("dogs")?);

  // The custom parser suppresses synonym expansion for double-quoted text.
  let smart = SmartQueryParser::new();
  assert_eq!(expanded, smart.parse("dogs")?);

  let unexpanded = Query::from(TermQuery::new(Term::from_text(FIELD, "dogs")));
  assert_eq!(unexpanded, smart.parse("\"dogs\"")?);
  Ok(())
}

/// Simple synonyms.
#[test]
fn test_synonyms() -> Result<()> {
  let mut expected = SynonymQueryBuilder::new(FIELD);
  expected.add_term(Term::from_text(FIELD, "dogs"))?;
  expected.add_term(Term::from_text(FIELD, "dog"))?;
  let expected = Query::from(expected.build());

  let analyzer = AnalyzerEnum::Custom(Box::new(MockSynonymAnalyzer::new(&mut random())));
  let mut qp = QueryParser::new(FIELD, analyzer);
  assert_eq!(expected, qp.parse("dogs")?);
  assert_eq!(expected, qp.parse("\"dogs\"")?);
  qp.base_mut().set_default_operator(Operator::And);
  assert_eq!(expected, qp.parse("dogs")?);
  assert_eq!(expected, qp.parse("\"dogs\"")?);
  let expected = Query::from(BoostQuery::new(expected, 2.0)?);
  assert_eq!(expected, qp.parse("dogs^2")?);
  assert_eq!(expected, qp.parse("\"dogs\"^2")?);
  Ok(())
}

/// Synonyms inside quotes form a multi-phrase query.
#[test]
fn test_synonyms_phrase() -> Result<()> {
  let mut expected_q_builder = MultiPhraseQuery::builder();
  expected_q_builder.add_term(Term::from_text(FIELD, "old"))?;
  expected_q_builder.add_terms([
    Term::from_text(FIELD, "dogs"),
    Term::from_text(FIELD, "dog"),
  ])?;
  let analyzer = AnalyzerEnum::Custom(Box::new(MockSynonymAnalyzer::new(&mut random())));
  let mut qp = QueryParser::new(FIELD, analyzer);

  assert_eq!(
    Query::from(expected_q_builder.clone().build()),
    qp.parse("\"old dogs\"")?
  );
  qp.base_mut().set_default_operator(Operator::And);
  assert_eq!(
    Query::from(expected_q_builder.clone().build()),
    qp.parse("\"old dogs\"")?
  );
  let expected = Query::from(BoostQuery::new(
    Query::from(expected_q_builder.clone().build()),
    2.0,
  )?);
  assert_eq!(expected, qp.parse("\"old dogs\"^2")?);
  expected_q_builder.set_slop(3)?;
  let expected = Query::from(BoostQuery::new(
    Query::from(expected_q_builder.build()),
    2.0,
  )?);
  assert_eq!(expected, qp.parse("\"old dogs\"~3^2")?);
  Ok(())
}

/// Adds the synonym `國` for `国`.
struct MockCjkSynonymFilter<T> {
  base: TokenFilterBase<T>,
  add_synonym: bool,
}

impl<T: TokenStream<Attrs = Attributes>> MockCjkSynonymFilter<T> {
  fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::PositionIncrement]);
    Self {
      base: TokenFilterBase::new(input),
      add_synonym: false,
    }
  }
}

impl<T: TokenStream<Attrs = Attributes>> Closeable for MockCjkSynonymFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for MockCjkSynonymFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.add_synonym {
      // Inject the synonym.
      let attributes = self.get_attribute_source_mut();
      attributes.clear_attributes()?;
      attributes.set_empty()?.append_str(Some("國"))?;
      attributes.set_position_increment(0)?;
      self.add_synonym = false;
      return Ok(true);
    }

    if self.base.input.increment_token()? {
      let (length, buffer) = self.get_attribute_source().char_term_buffer()?;
      self.add_synonym = buffer[..length] == ['国'];
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for MockCjkSynonymFilter<T> {}

struct MockCjkSynonymAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl MockCjkSynonymAnalyzer {
  fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Analyzer for MockCjkSynonymAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = SimpleCjkTokenizer::new();
    let stream = AnalyzerTokenStreams::Custom(Box::new(MockCjkSynonymFilter::new(tokenizer)));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MockCjkSynonymAnalyzer);

/// Simple CJK synonym test.
#[test]
fn test_cjk_synonym() -> Result<()> {
  let mut expected = SynonymQueryBuilder::new(FIELD);
  expected.add_term(Term::from_text(FIELD, "国"))?;
  expected.add_term(Term::from_text(FIELD, "國"))?;
  let expected: Query = expected.build().into();
  let mut qp = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(MockCjkSynonymAnalyzer::new())),
  );
  assert_eq!(expected, qp.parse("国")?);
  qp.base_mut().set_default_operator(Operator::And);
  assert_eq!(expected, qp.parse("国")?);
  let expected: Query = BoostQuery::new(expected, 2.0)?.into();
  assert_eq!(expected, qp.parse("国^2")?);
  Ok(())
}

/// Synonyms with the default OR operator.
#[test]
fn test_cjk_synonyms_or() -> Result<()> {
  let mut expected_b = BooleanQueryBuilder::new();
  expected_b.add(TermQuery::new(Term::from_text(FIELD, "中")), Occur::Should)?;
  let mut inner = SynonymQueryBuilder::new(FIELD);
  inner.add_term(Term::from_text(FIELD, "国"))?;
  inner.add_term(Term::from_text(FIELD, "國"))?;
  expected_b.add(inner.build(), Occur::Should)?;
  let expected: Query = expected_b.build().into();
  let qp = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(MockCjkSynonymAnalyzer::new())),
  );
  assert_eq!(expected, qp.parse("中国")?);
  let expected: Query = BoostQuery::new(expected, 2.0)?.into();
  assert_eq!(expected, qp.parse("中国^2")?);
  Ok(())
}

/// More complex synonyms with the default OR operator.
#[test]
fn test_cjk_synonyms_or2() -> Result<()> {
  let mut expected_b = BooleanQueryBuilder::new();
  expected_b.add(TermQuery::new(Term::from_text(FIELD, "中")), Occur::Should)?;
  let mut inner = SynonymQueryBuilder::new(FIELD);
  inner.add_term(Term::from_text(FIELD, "国"))?;
  inner.add_term(Term::from_text(FIELD, "國"))?;
  expected_b.add(inner.build(), Occur::Should)?;
  let mut inner2 = SynonymQueryBuilder::new(FIELD);
  inner2.add_term(Term::from_text(FIELD, "国"))?;
  inner2.add_term(Term::from_text(FIELD, "國"))?;
  expected_b.add(inner2.build(), Occur::Should)?;
  let expected: Query = expected_b.build().into();
  let qp = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(MockCjkSynonymAnalyzer::new())),
  );
  assert_eq!(expected, qp.parse("中国国")?);
  let expected: Query = BoostQuery::new(expected, 2.0)?.into();
  assert_eq!(expected, qp.parse("中国国^2")?);
  Ok(())
}

/// Synonyms with the default AND operator.
#[test]
fn test_cjk_synonyms_and() -> Result<()> {
  let mut expected_b = BooleanQueryBuilder::new();
  expected_b.add(TermQuery::new(Term::from_text(FIELD, "中")), Occur::Must)?;
  let mut inner = SynonymQueryBuilder::new(FIELD);
  inner.add_term(Term::from_text(FIELD, "国"))?;
  inner.add_term(Term::from_text(FIELD, "國"))?;
  expected_b.add(inner.build(), Occur::Must)?;
  let expected: Query = expected_b.build().into();
  let mut qp = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(MockCjkSynonymAnalyzer::new())),
  );
  qp.base_mut().set_default_operator(Operator::And);
  assert_eq!(expected, qp.parse("中国")?);
  let expected: Query = BoostQuery::new(expected, 2.0)?.into();
  assert_eq!(expected, qp.parse("中国^2")?);
  Ok(())
}

/// More complex synonyms with the default AND operator.
#[test]
fn test_cjk_synonyms_and2() -> Result<()> {
  let mut expected_b = BooleanQueryBuilder::new();
  expected_b.add(TermQuery::new(Term::from_text(FIELD, "中")), Occur::Must)?;
  let mut inner = SynonymQueryBuilder::new(FIELD);
  inner.add_term(Term::from_text(FIELD, "国"))?;
  inner.add_term(Term::from_text(FIELD, "國"))?;
  expected_b.add(inner.build(), Occur::Must)?;
  let mut inner2 = SynonymQueryBuilder::new(FIELD);
  inner2.add_term(Term::from_text(FIELD, "国"))?;
  inner2.add_term(Term::from_text(FIELD, "國"))?;
  expected_b.add(inner2.build(), Occur::Must)?;
  let expected: Query = expected_b.build().into();
  let mut qp = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(MockCjkSynonymAnalyzer::new())),
  );
  qp.base_mut().set_default_operator(Operator::And);
  assert_eq!(expected, qp.parse("中国国")?);
  let expected: Query = BoostQuery::new(expected, 2.0)?.into();
  assert_eq!(expected, qp.parse("中国国^2")?);
  Ok(())
}

/// Forms a multi-phrase query.
#[test]
fn test_cjk_synonyms_phrase() -> Result<()> {
  let mut expected_q_builder = MultiPhraseQuery::builder();
  expected_q_builder.add_term(Term::from_text(FIELD, "中"))?;
  expected_q_builder.add_terms([Term::from_text(FIELD, "国"), Term::from_text(FIELD, "國")])?;
  let mut qp = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(MockCjkSynonymAnalyzer::new())),
  );
  qp.base_mut().set_default_operator(Operator::And);
  assert_eq!(
    Query::from(expected_q_builder.clone().build()),
    qp.parse("\"中国\"")?
  );
  let expected: Query =
    BoostQuery::new(Query::from(expected_q_builder.clone().build()), 2.0)?.into();
  assert_eq!(expected, qp.parse("\"中国\"^2")?);
  expected_q_builder.set_slop(3)?;
  let expected: Query = BoostQuery::new(Query::from(expected_q_builder.build()), 2.0)?.into();
  assert_eq!(expected, qp.parse("\"中国\"~3^2")?);
  Ok(())
}

/// LUCENE-6677 checks that wildcard queries respect the determinization work limit.
#[test]
fn test_wildcard_determinize_work_limit() {
  let mut qp = QueryParser::new(FIELD, MockAnalyzer::new(&mut random()));
  qp.base_mut().set_determinize_work_limit(1);
  let error = qp
    .parse("a*aaaaaaa")
    .expect_err("expected determinization to exceed the work limit");
  assert!(matches!(
    error.kind(),
    LuceneErrorKind::TooComplexToDeterminize(_)
  ));
}

// TODO: Remove this specialization once the flexible standard parser
// supports multi-word synonyms.
#[test]
fn test_qpa() -> Result<()> {
  let test = TestQueryParser {
    split_on_whitespace: false,
  };
  let qp_analyzer: Arc<dyn Analyzer> = Arc::new(QpTestAnalyzer::new());
  test.assert_query_equals(
    "term phrase term",
    &qp_analyzer,
    "term phrase1 phrase2 term",
  )?;

  let mut cqpc = test.get_parser(Some(qp_analyzer))?;
  cqpc
    .base_mut()
    .set_default_operator(QueryParserBase::AND_OPERATOR);
  assert_query_equals(&cqpc, "term phrase term", "+term +phrase1 +phrase2 +term")?;
  Ok(())
}

// TODO: Move to QueryParserTestBase once the standard flexible parser supports this case.
#[test]
fn test_multi_word_synonyms() -> Result<()> {
  let analyzer = AnalyzerEnum::Custom(Box::new(MockSynonymAnalyzer::new(&mut random())));
  let mut dumb = QueryParser::new(FIELD, analyzer);
  dumb.set_split_on_whitespace(false)?;

  let guinea = TermQuery::new(Term::from_text(FIELD, "guinea"));
  let pig = TermQuery::new(Term::from_text(FIELD, "pig"));
  let cavy = TermQuery::new(Term::from_text(FIELD, "cavy"));

  // The synonym graph has two paths. One requires both guinea and pig, and the other matches cavy.
  let mut synonym = BooleanQueryBuilder::new();
  synonym.add(guinea, Occur::Must)?;
  synonym.add(pig, Occur::Must)?;
  let guinea_pig = synonym.build();

  let mut phrase_builder = PhraseQueryBuilder::new();
  phrase_builder.add_term(Term::from_text(FIELD, "guinea"))?;
  phrase_builder.add_term(Term::from_text(FIELD, "pig"))?;
  let phrase_guinea_pig = phrase_builder.build()?;

  let mut alternatives = BooleanQueryBuilder::new();
  alternatives.add(guinea_pig.clone(), Occur::Should)?;
  alternatives.add(cavy.clone(), Occur::Should)?;
  let mut graph_query = BooleanQueryBuilder::new();
  graph_query.add(alternatives.build(), Occur::Should)?;
  assert_eq!(Query::from(graph_query.build()), dumb.parse("guinea pig")?);

  let mut synonyms = BooleanQueryBuilder::new();
  synonyms.add(
    PhraseQuery::from_terms_no_slop(FIELD, ["guinea", "pig"])?,
    Occur::Should,
  )?;
  synonyms.add(
    TermQuery::new(Term::from_text(FIELD, "cavy")),
    Occur::Should,
  )?;
  assert_eq!(Query::from(synonyms.build()), dumb.parse("\"guinea pig\"")?);

  // The custom parser expands synonyms unless the user quotes the terms.
  let mut smart = SmartQueryParser::new();
  smart.parser.set_split_on_whitespace(false)?;
  let mut alternatives = BooleanQueryBuilder::new();
  alternatives.add(guinea_pig.clone(), Occur::Should)?;
  alternatives.add(cavy.clone(), Occur::Should)?;
  let mut graph_query = BooleanQueryBuilder::new();
  graph_query.add(alternatives.build(), Occur::Should)?;
  assert_eq!(Query::from(graph_query.build()), smart.parse("guinea pig")?);
  assert_eq!(
    Query::from(phrase_guinea_pig),
    smart.parse("\"guinea pig\"")?
  );

  // With the AND operator.
  dumb.base_mut().set_default_operator(Operator::And);
  let mut alternatives = BooleanQueryBuilder::new();
  alternatives.add(guinea_pig.clone(), Occur::Should)?;
  alternatives.add(cavy.clone(), Occur::Should)?;
  let mut graph_and_query = BooleanQueryBuilder::new();
  graph_and_query.add(alternatives.build(), Occur::Must)?;
  assert_eq!(
    Query::from(graph_and_query.build()),
    dumb.parse("guinea pig")?
  );

  let mut alternatives = BooleanQueryBuilder::new();
  alternatives.add(guinea_pig, Occur::Should)?;
  alternatives.add(cavy.clone(), Occur::Should)?;
  let mut graph_and_query = BooleanQueryBuilder::new();
  graph_and_query.add(alternatives.build(), Occur::Must)?;
  graph_and_query.add(cavy, Occur::Must)?;
  assert_eq!(
    Query::from(graph_and_query.build()),
    dumb.parse("guinea pig cavy")?
  );
  Ok(())
}

#[test]
fn test_enable_graph_queries() -> Result<()> {
  let analyzer = AnalyzerEnum::Custom(Box::new(MockSynonymAnalyzer::new(&mut random())));
  let mut dumb = QueryParser::new(FIELD, analyzer);
  dumb.set_split_on_whitespace(false)?;
  dumb
    .base_mut()
    .query_builder_mut()
    .set_enable_graph_queries(false);

  let pig = TermQuery::new(Term::from_text(FIELD, "pig"));

  // A multi-word synonym source forms a BooleanQuery when graph queries are disabled.
  let mut inner = SynonymQueryBuilder::new(FIELD);
  inner.add_term(Term::from_text(FIELD, "cavy"))?;
  inner.add_term(Term::from_text(FIELD, "guinea"))?;
  let mut b = BooleanQueryBuilder::new();
  b.add(inner.build(), Occur::Should)?;
  b.add(pig, Occur::Should)?;
  let query = Query::from(b.build());
  assert_eq!(query, dumb.parse("guinea pig")?);
  Ok(())
}

// TODO: Move to QueryParserTestBase once the standard flexible parser supports this case.
#[test]
fn test_operators_and_multi_word_synonyms() -> Result<()> {
  let a: Arc<dyn Analyzer> = Arc::new(MockSynonymAnalyzer::new(&mut random()));
  let test = TestQueryParser {
    split_on_whitespace: false,
  };

  // Operators should interrupt multiword analysis of adjacent words if they associate
  test.assert_query_equals("+guinea pig", &a, "+guinea pig")?;
  test.assert_query_equals("-guinea pig", &a, "-guinea pig")?;
  test.assert_query_equals("!guinea pig", &a, "-guinea pig")?;
  test.assert_query_equals("guinea* pig", &a, "guinea* pig")?;
  test.assert_query_equals("guinea? pig", &a, "guinea? pig")?;
  test.assert_query_equals("guinea~2 pig", &a, "guinea~2 pig")?;
  test.assert_query_equals("guinea^2 pig", &a, "(guinea)^2.0 pig")?;

  test.assert_query_equals("guinea +pig", &a, "guinea +pig")?;
  test.assert_query_equals("guinea -pig", &a, "guinea -pig")?;
  test.assert_query_equals("guinea !pig", &a, "guinea -pig")?;
  test.assert_query_equals("guinea pig*", &a, "guinea pig*")?;
  test.assert_query_equals("guinea pig?", &a, "guinea pig?")?;
  test.assert_query_equals("guinea pig~2", &a, "guinea pig~2")?;
  test.assert_query_equals("guinea pig^2", &a, "guinea (pig)^2.0")?;

  test.assert_query_equals("field:guinea pig", &a, "guinea pig")?;
  test.assert_query_equals("guinea field:pig", &a, "guinea pig")?;

  test.assert_query_equals("NOT guinea pig", &a, "-guinea pig")?;
  test.assert_query_equals("guinea NOT pig", &a, "guinea -pig")?;

  test.assert_query_equals("guinea pig AND dogs", &a, "guinea +pig +Synonym(dog dogs)")?;
  test.assert_query_equals("dogs AND guinea pig", &a, "+Synonym(dog dogs) +guinea pig")?;
  test.assert_query_equals("guinea pig && dogs", &a, "guinea +pig +Synonym(dog dogs)")?;
  test.assert_query_equals("dogs && guinea pig", &a, "+Synonym(dog dogs) +guinea pig")?;

  test.assert_query_equals("guinea pig OR dogs", &a, "guinea pig Synonym(dog dogs)")?;
  test.assert_query_equals("dogs OR guinea pig", &a, "Synonym(dog dogs) guinea pig")?;
  test.assert_query_equals("guinea pig || dogs", &a, "guinea pig Synonym(dog dogs)")?;
  test.assert_query_equals("dogs || guinea pig", &a, "Synonym(dog dogs) guinea pig")?;

  test.assert_query_equals("\"guinea\" pig", &a, "guinea pig")?;
  test.assert_query_equals("guinea \"pig\"", &a, "guinea pig")?;

  test.assert_query_equals("(guinea) pig", &a, "guinea pig")?;
  test.assert_query_equals("guinea (pig)", &a, "guinea pig")?;

  test.assert_query_equals("/guinea/ pig", &a, "/guinea/ pig")?;
  test.assert_query_equals("guinea /pig/", &a, "guinea /pig/")?;

  // Operators should not interrupt multiword analysis if they do not associate
  test.assert_query_equals("(guinea pig)", &a, "((+guinea +pig) cavy)")?;
  test.assert_query_equals("+(guinea pig)", &a, "+(((+guinea +pig) cavy))")?;
  test.assert_query_equals("-(guinea pig)", &a, "-(((+guinea +pig) cavy))")?;
  test.assert_query_equals("!(guinea pig)", &a, "-(((+guinea +pig) cavy))")?;
  test.assert_query_equals("NOT (guinea pig)", &a, "-(((+guinea +pig) cavy))")?;
  test.assert_query_equals("(guinea pig)^2", &a, "(((+guinea +pig) cavy))^2.0")?;

  test.assert_query_equals("field:(guinea pig)", &a, "((+guinea +pig) cavy)")?;

  test.assert_query_equals("+small guinea pig", &a, "+small ((+guinea +pig) cavy)")?;
  test.assert_query_equals("-small guinea pig", &a, "-small ((+guinea +pig) cavy)")?;
  test.assert_query_equals("!small guinea pig", &a, "-small ((+guinea +pig) cavy)")?;
  test.assert_query_equals("NOT small guinea pig", &a, "-small ((+guinea +pig) cavy)")?;
  test.assert_query_equals("small* guinea pig", &a, "small* ((+guinea +pig) cavy)")?;
  test.assert_query_equals("small? guinea pig", &a, "small? ((+guinea +pig) cavy)")?;
  test.assert_query_equals("\"small\" guinea pig", &a, "small ((+guinea +pig) cavy)")?;

  test.assert_query_equals("guinea pig +running", &a, "((+guinea +pig) cavy) +running")?;
  test.assert_query_equals("guinea pig -running", &a, "((+guinea +pig) cavy) -running")?;
  test.assert_query_equals("guinea pig !running", &a, "((+guinea +pig) cavy) -running")?;
  test.assert_query_equals(
    "guinea pig NOT running",
    &a,
    "((+guinea +pig) cavy) -running",
  )?;
  test.assert_query_equals("guinea pig running*", &a, "((+guinea +pig) cavy) running*")?;
  test.assert_query_equals("guinea pig running?", &a, "((+guinea +pig) cavy) running?")?;
  test.assert_query_equals(
    "guinea pig \"running\"",
    &a,
    "((+guinea +pig) cavy) running",
  )?;

  test.assert_query_equals("\"guinea pig\"~2", &a, "\"guinea pig\" cavy")?;

  test.assert_query_equals("field:\"guinea pig\"", &a, "\"guinea pig\" cavy")?;

  Ok(())
}

#[test]
fn test_operators_and_multi_word_synonyms_split_on_whitespace() -> Result<()> {
  let a: Arc<dyn Analyzer> = Arc::new(MockSynonymAnalyzer::new(&mut random()));
  let test = TestQueryParser {
    split_on_whitespace: true,
  };

  test.assert_query_equals("+guinea pig", &a, "+guinea pig")?;
  test.assert_query_equals("-guinea pig", &a, "-guinea pig")?;
  test.assert_query_equals("!guinea pig", &a, "-guinea pig")?;
  test.assert_query_equals("guinea* pig", &a, "guinea* pig")?;
  test.assert_query_equals("guinea? pig", &a, "guinea? pig")?;
  test.assert_query_equals("guinea~2 pig", &a, "guinea~2 pig")?;
  test.assert_query_equals("guinea^2 pig", &a, "(guinea)^2.0 pig")?;

  test.assert_query_equals("guinea +pig", &a, "guinea +pig")?;
  test.assert_query_equals("guinea -pig", &a, "guinea -pig")?;
  test.assert_query_equals("guinea !pig", &a, "guinea -pig")?;
  test.assert_query_equals("guinea pig*", &a, "guinea pig*")?;
  test.assert_query_equals("guinea pig?", &a, "guinea pig?")?;
  test.assert_query_equals("guinea pig~2", &a, "guinea pig~2")?;
  test.assert_query_equals("guinea pig^2", &a, "guinea (pig)^2.0")?;

  test.assert_query_equals("field:guinea pig", &a, "guinea pig")?;
  test.assert_query_equals("guinea field:pig", &a, "guinea pig")?;

  test.assert_query_equals("NOT guinea pig", &a, "-guinea pig")?;
  test.assert_query_equals("guinea NOT pig", &a, "guinea -pig")?;

  test.assert_query_equals("guinea pig AND dogs", &a, "guinea +pig +Synonym(dog dogs)")?;
  test.assert_query_equals("dogs AND guinea pig", &a, "+Synonym(dog dogs) +guinea pig")?;
  test.assert_query_equals("guinea pig && dogs", &a, "guinea +pig +Synonym(dog dogs)")?;
  test.assert_query_equals("dogs && guinea pig", &a, "+Synonym(dog dogs) +guinea pig")?;

  test.assert_query_equals("guinea pig OR dogs", &a, "guinea pig Synonym(dog dogs)")?;
  test.assert_query_equals("dogs OR guinea pig", &a, "Synonym(dog dogs) guinea pig")?;
  test.assert_query_equals("guinea pig || dogs", &a, "guinea pig Synonym(dog dogs)")?;
  test.assert_query_equals("dogs || guinea pig", &a, "Synonym(dog dogs) guinea pig")?;

  test.assert_query_equals("\"guinea\" pig", &a, "guinea pig")?;
  test.assert_query_equals("guinea \"pig\"", &a, "guinea pig")?;

  test.assert_query_equals("(guinea) pig", &a, "guinea pig")?;
  test.assert_query_equals("guinea (pig)", &a, "guinea pig")?;

  test.assert_query_equals("/guinea/ pig", &a, "/guinea/ pig")?;
  test.assert_query_equals("guinea /pig/", &a, "guinea /pig/")?;

  test.assert_query_equals("(guinea pig)", &a, "guinea pig")?;
  test.assert_query_equals("+(guinea pig)", &a, "+(guinea pig)")?;
  test.assert_query_equals("-(guinea pig)", &a, "-(guinea pig)")?;
  test.assert_query_equals("!(guinea pig)", &a, "-(guinea pig)")?;
  test.assert_query_equals("NOT (guinea pig)", &a, "-(guinea pig)")?;
  test.assert_query_equals("(guinea pig)^2", &a, "(guinea pig)^2.0")?;

  test.assert_query_equals("field:(guinea pig)", &a, "guinea pig")?;

  test.assert_query_equals("+small guinea pig", &a, "+small guinea pig")?;
  test.assert_query_equals("-small guinea pig", &a, "-small guinea pig")?;
  test.assert_query_equals("!small guinea pig", &a, "-small guinea pig")?;
  test.assert_query_equals("NOT small guinea pig", &a, "-small guinea pig")?;
  test.assert_query_equals("small* guinea pig", &a, "small* guinea pig")?;
  test.assert_query_equals("small? guinea pig", &a, "small? guinea pig")?;
  test.assert_query_equals("\"small\" guinea pig", &a, "small guinea pig")?;

  test.assert_query_equals("guinea pig +running", &a, "guinea pig +running")?;
  test.assert_query_equals("guinea pig -running", &a, "guinea pig -running")?;
  test.assert_query_equals("guinea pig !running", &a, "guinea pig -running")?;
  test.assert_query_equals("guinea pig NOT running", &a, "guinea pig -running")?;
  test.assert_query_equals("guinea pig running*", &a, "guinea pig running*")?;
  test.assert_query_equals("guinea pig running?", &a, "guinea pig running?")?;
  test.assert_query_equals("guinea pig \"running\"", &a, "guinea pig running")?;

  test.assert_query_equals("\"guinea pig\"~2", &a, "\"guinea pig\" cavy")?;

  test.assert_query_equals("field:\"guinea pig\"", &a, "\"guinea pig\" cavy")?;

  Ok(())
}

#[test]
fn test_default_split_on_whitespace() -> Result<()> {
  let analyzer = AnalyzerEnum::Custom(Box::new(MockSynonymAnalyzer::new(&mut random())));
  let parser = QueryParser::new(FIELD, analyzer);

  // Splitting on whitespace is disabled by default.
  assert!(!parser.get_split_on_whitespace());

  // The multi-word synonym creates alternatives starting at the same position.
  let guinea = TermQuery::new(Term::from_text(FIELD, "guinea"));
  let pig = TermQuery::new(Term::from_text(FIELD, "pig"));
  let cavy = TermQuery::new(Term::from_text(FIELD, "cavy"));

  // The synonym graph has two paths. One requires both guinea and pig, and the other matches cavy.
  let mut synonym = BooleanQueryBuilder::new();
  synonym.add(guinea, Occur::Must)?;
  synonym.add(pig, Occur::Must)?;
  let guinea_pig = synonym.build();

  let mut alternatives = BooleanQueryBuilder::new();
  alternatives.add(guinea_pig, Occur::Should)?;
  alternatives.add(cavy, Occur::Should)?;
  let mut graph_query = BooleanQueryBuilder::new();
  graph_query.add(alternatives.build(), Occur::Should)?;
  assert_eq!(
    Query::from(graph_query.build()),
    parser.parse("guinea pig")?
  );

  let test = TestQueryParser::default();
  let a: Arc<dyn Analyzer> = Arc::new(MockSynonymAnalyzer::new(&mut random()));
  test.assert_query_equals("guinea pig", &a, "((+guinea +pig) cavy)")?;
  Ok(())
}

#[test]
fn test_wildcard_alone() -> Result<()> {
  // A bare wildcard can be useful in a concordance.
  let mut parser = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(AsciiAnalyzer::default())),
  );
  parser.base_mut().set_allow_leading_wildcard(false);
  let error = parser
    .parse("*")
    .expect_err("bare wildcard on a regular field");
  assert!(matches!(error.kind(), LuceneErrorKind::Parse { .. }));

  let mut parser2 = QueryParser::new(
    "*",
    AnalyzerEnum::Custom(Box::new(AsciiAnalyzer::default())),
  );
  parser2.base_mut().set_allow_leading_wildcard(false);
  assert_eq!(
    Query::MatchAllDocs(MatchAllDocsQuery::new()),
    parser2.parse("*")?
  );
  Ok(())
}

#[test]
fn test_wild_card_escapes() -> Result<()> {
  let analyzer: Arc<dyn Analyzer> = Arc::new(AsciiAnalyzer::default());
  let parser = QueryParser::new(FIELD, AnalyzerEnum::Custom(Box::new(Arc::clone(&analyzer))));
  assert!(is_a_hit(parser.parse("mö*tley")?, "moatley", &analyzer)?);
  // Wildcard analysis requires at least one genuine wildcard, hence the
  // unescaped star before the y.
  assert!(is_a_hit(parser.parse("mö\\*tl*y")?, "mo*tley", &analyzer)?);
  // Escaped backslash followed by an unescaped wildcard.
  assert!(is_a_hit(
    parser.parse("mö\\\\*tley")?,
    "mo\\atley",
    &analyzer
  )?);
  // Escaped wildcard followed by an unescaped wildcard.
  assert!(is_a_hit(parser.parse("mö\\??ley")?, "mo?tley", &analyzer)?);

  // The first star is escaped. An indexed term without a literal star must miss.
  assert!(!is_a_hit(parser.parse("mö\\*tl*y")?, "moatley", &analyzer)?);
  Ok(())
}

#[test]
fn test_wildcard_does_not_normalize_escaped_chars() -> Result<()> {
  let ascii_analyzer: Arc<dyn Analyzer> = Arc::new(AsciiAnalyzer::default());
  let keyword_analyzer: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::new(&mut random()));
  let parser = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(Arc::clone(&ascii_analyzer))),
  );

  assert!(is_a_hit(parser.parse("e*e")?, "étude", &ascii_analyzer)?);
  assert!(is_a_hit(parser.parse("é*e")?, "etude", &ascii_analyzer)?);
  assert!(!is_a_hit(parser.parse("\\é*e")?, "etude", &ascii_analyzer)?);
  assert!(is_a_hit(
    parser.parse("\\é*e")?,
    "étude",
    &keyword_analyzer
  )?);
  Ok(())
}

#[test]
fn test_wild_card_query() -> Result<()> {
  let mut parser = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(AsciiAnalyzer::default())),
  );
  parser.base_mut().set_allow_leading_wildcard(true);
  assert_query_equals(&parser, "*bersetzung über*ung", "*bersetzung uber*ung")?;
  parser.base_mut().set_allow_leading_wildcard(false);
  assert_query_equals(
    &parser,
    "Mötley Crüe Mötl?* Crü?",
    "motley crue motl?* cru?",
  )?;
  assert_query_equals(
    &parser,
    "Renée Zellweger Ren?? Zellw?ger",
    "renee zellweger ren?? zellw?ger",
  )?;
  Ok(())
}

#[test]
fn test_prefix_query() -> Result<()> {
  let parser = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(AsciiAnalyzer::default())),
  );
  assert_query_equals(&parser, "übersetzung übersetz*", "ubersetzung ubersetz*")?;
  assert_query_equals(&parser, "Mötley Crüe Mötl* crü*", "motley crue motl* cru*")?;
  assert_query_equals(&parser, "René? Zellw*", "rene? zellw*")?;
  Ok(())
}

#[test]
fn test_range_query() -> Result<()> {
  let parser = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(AsciiAnalyzer::default())),
  );
  assert_query_equals(&parser, "[aa TO bb]", "[aa TO bb]")?;
  assert_query_equals(&parser, "{Anaïs TO Zoé}", "{anais TO zoe}")?;
  Ok(())
}

#[test]
fn test_fuzzy_query() -> Result<()> {
  let parser = QueryParser::new(
    FIELD,
    AnalyzerEnum::Custom(Box::new(AsciiAnalyzer::default())),
  );
  assert_query_equals(
    &parser,
    "Übersetzung Übersetzung~0.9",
    "ubersetzung ubersetzung~1",
  )?;
  assert_query_equals(
    &parser,
    "Mötley Crüe Mötley~0.75 Crüe~0.5",
    "motley crue motley~1 crue~2",
  )?;
  assert_query_equals(
    &parser,
    "Renée Zellweger Renée~0.9 Zellweger~",
    "renee zellweger renee~0 zellweger~2",
  )?;
  Ok(())
}

struct FoldingFilter<TS: TokenStream> {
  token_filter_base: TokenFilterBase<TS>,
}

impl<TS: TokenStream> FoldingFilter<TS> {
  fn new(input: TS) -> Self {
    Self {
      token_filter_base: TokenFilterBase::new(input),
    }
  }
}

impl<TS: TokenStream> Closeable for FoldingFilter<TS> {
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}

impl<TS: TokenStream> TokenStream for FoldingFilter<TS> {
  type Attrs = TS::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      let attr = self.get_attribute_source_mut();
      let length = attr.length()?;
      for ch in &mut attr.buffer_mut()?[..length] {
        match *ch {
          'ü' => *ch = 'u',
          'ö' => *ch = 'o',
          'é' => *ch = 'e',
          'ï' => *ch = 'i',
          _ => {},
        }
      }
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn end(&mut self) -> Result<()> {
    self.token_filter_base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.token_filter_base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.token_filter_base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.token_filter_base.get_attribute_source_mut()
  }
}

impl<TS: TokenStream> TokenFilter for FoldingFilter<TS> {}

#[derive(Default)]
struct AsciiAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for AsciiAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::new(random());
    let stream = AnalyzerTokenStreams::Custom(Box::new(FoldingFilter::new(tokenizer)));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn normalize_from_ts(
    &self,
    _field_name: &str,
    input: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> =
      Box::new(FoldingFilter::new(MockLowerCaseFilter::new(input)));
    Ok(stream.into())
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(AsciiAnalyzer);

// LUCENE-4176
#[test]
fn test_byte_terms() -> Result<()> {
  let s = "เข";
  let analyzer: Arc<dyn Analyzer> = Arc::new(MockBytesAnalyzer::new());
  let qp = QueryParser::new(FIELD, AnalyzerEnum::Custom(Box::new(Arc::clone(&analyzer))));

  assert!(is_a_hit(qp.parse("[เข TO เข]")?, s, &analyzer)?);
  assert!(is_a_hit(qp.parse("เข~1")?, s, &analyzer)?);
  assert!(is_a_hit(qp.parse("เข*")?, s, &analyzer)?);
  assert!(is_a_hit(qp.parse("เ*")?, s, &analyzer)?);
  assert!(is_a_hit(qp.parse("เ??")?, s, &analyzer)?);
  Ok(())
}

// LUCENE-7533
#[test]
fn test_split_on_whitespace_with_auto_generate_phrase_queries() -> Result<()> {
  let mut qp = QueryParser::new(FIELD, MockAnalyzer::new(&mut random()));
  let error = (|| {
    qp.set_split_on_whitespace(false)?;
    qp.set_auto_generate_phrase_queries(true)
  })()
  .unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));

  let mut qp2 = QueryParser::new(FIELD, MockAnalyzer::new(&mut random()));
  let error = (|| {
    qp2.set_split_on_whitespace(true)?;
    qp2.set_auto_generate_phrase_queries(true)?;
    qp2.set_split_on_whitespace(false)
  })()
  .unwrap_err();
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

fn is_a_hit(q: Query, content: &str, analyzer: &Arc<dyn Analyzer>) -> Result<bool> {
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::with_analyzer(
    &mut random,
    Arc::clone(&directory),
    AnalyzerEnum::Custom(Box::new(Arc::clone(analyzer))),
  )?;
  let mut doc = Document::new();
  let mut field_type = FieldType::new();
  field_type.set_index_options(IndexOptions::DocsAndFreqsAndPositions)?;
  field_type.set_tokenized(true)?;
  field_type.set_stored(true)?;
  doc.add(Field::from_string(FIELD, content, field_type)?);
  writer.add_document(&mut random, doc)?;
  writer.close(&mut random)?;
  let reader = directory_reader::open(Arc::clone(&directory))?;
  let searcher = IndexSearcher::new(reader.get_context()?)?;

  let hits = searcher.count(q)?;
  searcher.get_index_reader().close()?;
  directory.close()?;
  Ok(hits == 1)
}
