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
use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Local, NaiveDate, TimeZone as _};

use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{
  AnalyzerTokenStreams, NormalizeTokenStream, TokenStream, TokenStreamAttributes,
};
use crate::core::analysis::tokenizer::TokenizerBase;
use crate::core::document::date_tools::{DateTools, Resolution};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::index_searcher::{get_max_clause_count, set_max_clause_count};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::multi_term_query::{
  ConstantScoreBlendedRewrite, MultiTermQuery, MultiTermQuerySet,
};
use crate::core::search::phrase_query::{Builder as PhraseQueryBuilder, PhraseQuery};
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::regexp_query::RegexpQuery;
use crate::core::search::scoring_rewrite::ScoringBooleanRewrite;
use crate::core::search::term_query::TermQuery;
use crate::core::search::term_range_query::TermRangeQuery;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::automation::{
  automata::Automata, automaton_provider::DefaultProvider,
  character_run_automaton::CharacterRunAutomaton, operations::Operations, reg_exp::RegExp,
};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::queryparser::classic::query_parser::QueryParser;
use crate::queryparser::classic::query_parser_base::{ClassicQueryParser, QueryParserBase};
use crate::queryparser::flexible::standard::common_query_parser_configuration::{
  CommonQueryParserConfiguration, Locale, TimeZone,
};
use crate::test::queryparser::classic::test_query_parser::TestQueryParser;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_lower_case_filter::MockLowerCaseFilter;
use crate::test_framework::core::analysis::mock_token_filter::ENGLISH_STOPSET;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_searcher, new_text_field, random,
};

/// Shared tests for query parser implementations.
// TODO: Separate the classic parser's specific tests so the flexible
// parser can reuse the independent parts.
#[allow(dead_code)] // for quick search
struct QueryParserTestBase;

pub(in crate::test::queryparser) const FIELD: &str = "field";

/// Discards "stop" and expands "phrase" into "phrase1 phrase2".
struct QpTestFilter<T> {
  base: TokenFilterBase<T>,
  in_phrase: bool,
  saved_start: i32,
  saved_end: i32,
}

impl<T: TokenStream<Attrs = Attributes>> QpTestFilter<T> {
  fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::Offset]);
    Self {
      base: TokenFilterBase::new(input),
      in_phrase: false,
      saved_start: 0,
      saved_end: 0,
    }
  }
}

impl<T: TokenStream<Attrs = Attributes>> Closeable for QpTestFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for QpTestFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.in_phrase {
      self.in_phrase = false;
      let (start, end) = (self.saved_start, self.saved_end);
      let attributes = self.base.get_attribute_source_mut();
      attributes.clear_attributes()?;
      attributes.append_str(Some("phrase2"))?;
      attributes.set_offset(start, end)?;
      return Ok(true);
    }

    while self.base.input.increment_token()? {
      let attributes = self.base.get_attribute_source_mut();
      let term = &attributes.buffer()?[..attributes.length()?];
      if term.iter().copied().eq("phrase".chars()) {
        self.in_phrase = true;
        self.saved_start = attributes.start_offset()?;
        self.saved_end = attributes.end_offset()?;
        attributes.set_empty()?.append_str(Some("phrase1"))?;
        attributes.set_offset(self.saved_start, self.saved_end)?;
        return Ok(true);
      } else if !term.iter().copied().eq("stop".chars()) {
        return Ok(true);
      }
    }
    Ok(false)
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for QpTestFilter<T> {}

/// Filters a mock tokenizer with the test stop-word and phrase filter.
pub(in crate::test::queryparser) struct QpTestAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl QpTestAnalyzer {
  pub(in crate::test::queryparser) fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Analyzer for QpTestAnalyzer {
  /// Lowercases tokens, skips `stop` and expands `phrase` to `phrase1` and
  /// `phrase2` with the original token's offsets.
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
    let filter = QpTestFilter::new(tokenizer);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(QpTestAnalyzer);

fn get_parser(analyzer: Option<Arc<dyn Analyzer>>) -> Result<QueryParser> {
  TestQueryParser::default().get_parser(analyzer)
}

pub(in crate::test::queryparser) fn assert_query_equals<P: ClassicQueryParser + ?Sized>(
  parser: &P,
  query: &str,
  expected: &str,
) -> Result<()> {
  assert_eq!(
    expected,
    parser.parse(query)?.to_string(FIELD)?,
    "{query:?}"
  );
  Ok(())
}

fn assert_query_equals_with_analyzer(
  query: &str,
  analyzer: Option<Arc<dyn Analyzer>>,
  expected: &str,
) -> Result<()> {
  assert_query_equals(&get_parser(analyzer)?, query, expected)
}

fn assert_match_no_docs_query(query: &Query) {
  let matches_no_docs = match query {
    // An explicit match-none query is valid.
    Query::MatchNoDocs(_) => true,
    // An empty Boolean query also matches no documents.
    Query::Boolean(query) => query.clauses().is_empty(),
    _ => false,
  };
  assert!(
    matches_no_docs,
    "expected MatchNoDocsQuery or an empty BooleanQuery but got: {query:?}"
  );
}

fn assert_escaped_query_equals(query: &str, expected: &str) {
  assert_eq!(expected, QueryParserBase::escape(query), "{query:?}");
}

fn assert_wildcard_query_equals(
  query: &str,
  expected: &str,
  allow_leading_wildcard: bool,
) -> Result<()> {
  let mut qp = get_parser(None)?;
  qp.base_mut()
    .set_allow_leading_wildcard(allow_leading_wildcard);
  assert_query_equals(&qp, query, expected)
}

fn assert_query_equals_doa(query: &str, expected: &str) -> Result<()> {
  let mut qp = get_parser(None)?;
  qp.base_mut()
    .set_default_operator(QueryParserBase::AND_OPERATOR);
  assert_query_equals(&qp, query, expected)
}

#[test]
fn test_cjk() -> Result<()> {
  // An ideographic space is as wide as a CJK character cell.
  // The original test used Google Translate for the Japanese word 用語 ("term").
  assert_query_equals_with_analyzer("term\u{3000}term\u{3000}term", None, "term term term")?;
  assert_query_equals_with_analyzer("用語\u{3000}用語\u{3000}用語", None, "用語 用語 用語")?;
  Ok(())
}

/// Emits each character as its own token, like StandardAnalyzer for CJK ideographs.
pub(in crate::test::queryparser) struct SimpleCjkTokenizer {
  base: TokenizerBase,
}

impl SimpleCjkTokenizer {
  pub(in crate::test::queryparser) fn new() -> Self {
    Self {
      base: TokenizerBase::new(Attributes::default()),
    }
  }
}

impl Closeable for SimpleCjkTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl TokenStream for SimpleCjkTokenizer {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    let mut ch = ['\0'];
    if self.base.input.read_buf(&mut ch)? < 0 {
      return Ok(false);
    }
    let attributes = self.get_attribute_source_mut();
    attributes.clear_attributes()?;
    attributes.set_empty()?.append_char(ch[0])?;
    Ok(true)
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

/// Emits individual CJK characters as terms.
#[derive(Default)]
struct SimpleCjkAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for SimpleCjkAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let mut tokenizer = SimpleCjkTokenizer::new();
    tokenizer
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(tokenizer)),
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(SimpleCjkAnalyzer);

#[test]
fn test_cjk_term() -> Result<()> {
  // Use each CJK character as a separate term.
  let analyzer = SimpleCjkAnalyzer::default();

  let mut expected = BooleanQueryBuilder::new();
  expected.add(TermQuery::new(Term::from_text(FIELD, "中")), Occur::Should)?;
  expected.add(TermQuery::new(Term::from_text(FIELD, "国")), Occur::Should)?;

  let qp = get_parser(Some(Arc::new(analyzer)))?;
  assert_eq!(Query::from(expected.build()), qp.parse("中国")?);
  Ok(())
}

#[test]
fn test_cjk_boosted_term() -> Result<()> {
  // Use each CJK character as a separate term.
  let analyzer = SimpleCjkAnalyzer::default();

  let mut expected_b = BooleanQueryBuilder::new();
  expected_b.add(TermQuery::new(Term::from_text(FIELD, "中")), Occur::Should)?;
  expected_b.add(TermQuery::new(Term::from_text(FIELD, "国")), Occur::Should)?;
  let expected = Query::from(BoostQuery::new(expected_b.build(), 0.5)?);

  let qp = get_parser(Some(Arc::new(analyzer)))?;
  assert_eq!(expected, qp.parse("中国^0.5")?);
  Ok(())
}

#[test]
fn test_cjk_phrase() -> Result<()> {
  // Use each CJK character as a separate term.
  let analyzer = SimpleCjkAnalyzer::default();
  let expected = Query::from(PhraseQuery::from_terms_no_slop(FIELD, ["中", "国"])?);

  let qp = get_parser(Some(Arc::new(analyzer)))?;
  assert_eq!(expected, qp.parse("\"中国\"")?);
  Ok(())
}

#[test]
fn test_cjk_boosted_phrase() -> Result<()> {
  // Use each CJK character as a separate term.
  let analyzer = SimpleCjkAnalyzer::default();
  let expected = PhraseQuery::from_terms_no_slop(FIELD, ["中", "国"])?;
  let expected = Query::from(BoostQuery::new(expected, 0.5)?);

  let qp = get_parser(Some(Arc::new(analyzer)))?;
  assert_eq!(expected, qp.parse("\"中国\"^0.5")?);
  Ok(())
}

#[test]
fn test_cjk_sloppy_phrase() -> Result<()> {
  // Use each CJK character as a separate term.
  let analyzer = SimpleCjkAnalyzer::default();
  let expected = Query::from(PhraseQuery::from_terms(3, FIELD, ["中", "国"])?);

  let qp = get_parser(Some(Arc::new(analyzer)))?;
  assert_eq!(expected, qp.parse("\"中国\"~3")?);
  Ok(())
}

#[test]
fn test_auto_generate_phrase_queries_on() -> Result<()> {
  // Use each CJK character as a separate term.
  let analyzer = SimpleCjkAnalyzer::default();
  let expected = Query::from(PhraseQuery::from_terms_no_slop(FIELD, ["中", "国"])?);

  let mut qp = get_parser(Some(Arc::new(analyzer)))?;
  // Automatic phrase generation in the classic parser requires whitespace splitting.
  qp.set_split_on_whitespace(true)?; // LUCENE-7533
  qp.set_auto_generate_phrase_queries(true)?;
  assert_eq!(expected, qp.parse("中国")?);
  Ok(())
}

#[test]
fn test_simple() -> Result<()> {
  assert_query_equals_with_analyzer("term term term", None, "term term term")?;
  assert_query_equals_with_analyzer(
    "türm term term",
    Some(Arc::new(MockAnalyzer::new(&mut random()))),
    "türm term term",
  )?;
  assert_query_equals_with_analyzer(
    "ümlaut",
    Some(Arc::new(MockAnalyzer::new(&mut random()))),
    "ümlaut",
  )?;

  // FIXME: Extend MockAnalyzer to support these disabled KeywordAnalyzer cases.
  // assert_query_equals_with_analyzer("\"\"", Some(keyword.clone()), "")?;
  // assert_query_equals_with_analyzer("foo:\"\"", Some(keyword), "foo:")?;

  assert_query_equals_with_analyzer("a AND b", None, "+a +b")?;
  assert_query_equals_with_analyzer("(a AND b)", None, "+a +b")?;
  assert_query_equals_with_analyzer("c OR (a AND b)", None, "c (+a +b)")?;
  assert_query_equals_with_analyzer("a AND NOT b", None, "+a -b")?;
  assert_query_equals_with_analyzer("a AND -b", None, "+a -b")?;
  assert_query_equals_with_analyzer("a AND !b", None, "+a -b")?;
  assert_query_equals_with_analyzer("a && b", None, "+a +b")?;
  // assert_query_equals_with_analyzer("a && ! b", None, "+a -b")?;

  assert_query_equals_with_analyzer("a OR b", None, "a b")?;
  assert_query_equals_with_analyzer("a || b", None, "a b")?;
  assert_query_equals_with_analyzer("a OR !b", None, "a -b")?;
  // assert_query_equals_with_analyzer("a OR ! b", None, "a -b")?;
  assert_query_equals_with_analyzer("a OR -b", None, "a -b")?;

  assert_query_equals_with_analyzer("+term -term term", None, "+term -term term")?;
  assert_query_equals_with_analyzer(
    "foo:term AND field:anotherTerm",
    None,
    "+foo:term +anotherterm",
  )?;
  assert_query_equals_with_analyzer(
    "term AND \"phrase phrase\"",
    None,
    "+term +\"phrase phrase\"",
  )?;
  assert_query_equals_with_analyzer("\"hello there\"", None, "\"hello there\"")?;
  assert!(matches!(
    get_parser(None)?.parse("a AND b")?,
    Query::Boolean(_)
  ));
  assert!(matches!(get_parser(None)?.parse("hello")?, Query::Term(_)));
  assert!(matches!(
    get_parser(None)?.parse("\"hello there\"")?,
    Query::Phrase(_)
  ));

  assert_query_equals_with_analyzer("germ term^2.0", None, "germ (term)^2.0")?;
  assert_query_equals_with_analyzer("(term)^2.0", None, "(term)^2.0")?;
  assert_query_equals_with_analyzer("(germ term)^2.0", None, "(germ term)^2.0")?;
  assert_query_equals_with_analyzer("term^2.0", None, "(term)^2.0")?;
  assert_query_equals_with_analyzer("term^2", None, "(term)^2.0")?;
  assert_query_equals_with_analyzer("\"germ term\"^2.0", None, "(\"germ term\")^2.0")?;
  assert_query_equals_with_analyzer("\"term germ\"^2", None, "(\"term germ\")^2.0")?;

  assert_query_equals_with_analyzer(
    "(foo OR bar) AND (baz OR boo)",
    None,
    "+(foo bar) +(baz boo)",
  )?;
  assert_query_equals_with_analyzer("((a OR b) AND NOT c) OR d", None, "(+(a b) -c) d")?;
  assert_query_equals_with_analyzer(
    "+(apple \"steve jobs\") -(foo bar baz)",
    None,
    "+(apple \"steve jobs\") -(foo bar baz)",
  )?;
  assert_query_equals_with_analyzer(
    "+title:(dog OR cat) -author:\"bob dole\"",
    None,
    "+(title:dog title:cat) -author:\"bob dole\"",
  )?;
  Ok(())
}

// Implemented by the classic TestQueryParser.
#[test]
fn test_default_operator() {}

#[test]
fn test_operator_vs_whitespace() -> Result<()> {
  // LUCENE-2566. +, -, and ! act as operators only when directly adjacent
  // to the operand, with no intervening whitespace.
  #[derive(Default)]
  struct OperatorWhitespaceAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for OperatorWhitespaceAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(tokenizer)),
        None,
      ))
    }

    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  crate::impl_analyzer_close!(OperatorWhitespaceAnalyzer);

  let a: Arc<dyn Analyzer> = Arc::new(OperatorWhitespaceAnalyzer::default());
  assert_query_equals_with_analyzer("a - b", Some(Arc::clone(&a)), "a - b")?;
  assert_query_equals_with_analyzer("a + b", Some(Arc::clone(&a)), "a + b")?;
  assert_query_equals_with_analyzer("a ! b", Some(a), "a ! b")?;
  Ok(())
}

#[test]
fn test_punct() -> Result<()> {
  let a: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    false,
  ));
  assert_query_equals_with_analyzer("a&b", Some(Arc::clone(&a)), "a&b")?;
  assert_query_equals_with_analyzer("a&&b", Some(Arc::clone(&a)), "a&&b")?;
  assert_query_equals_with_analyzer(".NET", Some(a), ".NET")?;
  Ok(())
}

#[test]
fn test_slop() -> Result<()> {
  assert_query_equals_with_analyzer("\"term germ\"~2", None, "\"term germ\"~2")?;
  assert_query_equals_with_analyzer("\"term germ\"~2 flork", None, "\"term germ\"~2 flork")?;
  assert_query_equals_with_analyzer("\"term\"~2", None, "term")?;
  assert_query_equals_with_analyzer("\" \"~2 germ", None, "germ")?;
  assert_query_equals_with_analyzer("\"term germ\"~2^2", None, "(\"term germ\"~2)^2.0")?;
  Ok(())
}

#[test]
fn test_number() -> Result<()> {
  // The simple analyzer ignores the numbers.
  assert_match_no_docs_query(&get_parser(None)?.parse("3")?);
  assert_query_equals_with_analyzer("term 1.0 1 2", None, "term")?;
  assert_query_equals_with_analyzer("term term1 term2", None, "term term term")?;

  let a: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    true,
  ));
  assert_query_equals_with_analyzer("3", Some(Arc::clone(&a)), "3")?;
  assert_query_equals_with_analyzer("term 1.0 1 2", Some(Arc::clone(&a)), "term 1.0 1 2")?;
  assert_query_equals_with_analyzer("term term1 term2", Some(a), "term term1 term2")?;
  Ok(())
}

#[test]
fn test_wildcard() -> Result<()> {
  assert_query_equals_with_analyzer("term*", None, "term*")?;
  assert_query_equals_with_analyzer("term*^2", None, "(term*)^2.0")?;
  assert_query_equals_with_analyzer("term~", None, "term~2")?;
  assert_query_equals_with_analyzer("term~1", None, "term~1")?;
  assert_query_equals_with_analyzer("term~0.7", None, "term~1")?;
  assert_query_equals_with_analyzer("term~^3", None, "(term~2)^3.0")?;
  assert_query_equals_with_analyzer("term*germ", None, "term*germ")?;
  assert_query_equals_with_analyzer("term*germ^3", None, "(term*germ)^3.0")?;

  assert!(matches!(
    get_parser(None)?.parse("term*")?,
    Query::MultiTermQuery(MultiTermQuerySet::Prefix(_))
  ));
  assert!(matches!(
    get_parser(None)?.parse("term*^2")?,
    Query::Boost(_)
  ));
  let Query::Boost(boosted) = get_parser(None)?.parse("term*^2")? else {
    panic!("expected a BoostQuery");
  };
  assert!(matches!(
    boosted.get_query(),
    Query::MultiTermQuery(MultiTermQuerySet::Prefix(_))
  ));
  assert!(matches!(
    get_parser(None)?.parse("term~")?,
    Query::MultiTermQuery(MultiTermQuerySet::Fuzzy(_))
  ));
  assert!(matches!(
    get_parser(None)?.parse("term~0.7")?,
    Query::MultiTermQuery(MultiTermQuerySet::Fuzzy(_))
  ));
  let Query::MultiTermQuery(MultiTermQuerySet::Fuzzy(fq)) = get_parser(None)?.parse("term~0.7")?
  else {
    panic!("expected a FuzzyQuery");
  };
  assert_eq!(1, fq.get_max_edits());
  assert_eq!(FuzzyQuery::DEFAULT_PREFIX_LENGTH, fq.get_prefix_length());
  let Query::MultiTermQuery(MultiTermQuerySet::Fuzzy(fq)) = get_parser(None)?.parse("term~")?
  else {
    panic!("expected a FuzzyQuery");
  };
  assert_eq!(2, fq.get_max_edits());
  assert_eq!(FuzzyQuery::DEFAULT_PREFIX_LENGTH, fq.get_prefix_length());

  assert_parse_exception("term~1.1")?; // Above 1, fractional edit distances are invalid.

  assert!(matches!(
    get_parser(None)?.parse("term*germ")?,
    Query::MultiTermQuery(MultiTermQuerySet::Wildcard(_))
  ));

  // Check lowercasing with wildcard parser configuration, first for prefix queries.
  // Default behavior converts the term to lowercase.
  assert_wildcard_query_equals("Term*", "term*", false)?;
  // Check the explicit lowercase result for each spelling.
  assert_wildcard_query_equals("term*", "term*", false)?;
  assert_wildcard_query_equals("Term*", "term*", false)?;
  assert_wildcard_query_equals("TERM*", "term*", false)?;
  // Full wildcard queries.
  // Default behavior converts the term to lowercase.
  assert_wildcard_query_equals("Te?m", "te?m", false)?;
  // Check the explicit lowercase result for each spelling.
  assert_wildcard_query_equals("te?m", "te?m", false)?;
  assert_wildcard_query_equals("Te?m", "te?m", false)?;
  assert_wildcard_query_equals("TE?M", "te?m", false)?;
  assert_wildcard_query_equals("Te?m*gerM", "te?m*germ", false)?;
  // Fuzzy queries.
  assert_wildcard_query_equals("Term~", "term~2", false)?;
  // Range queries.
  assert_wildcard_query_equals("[A TO C]", "[a TO c]", false)?;

  // Suffix queries are first disallowed.
  let error = assert_wildcard_query_equals("*Term", "*term", false)
    .expect_err("leading wildcard should produce a parse error");
  assert!(matches!(error.kind(), LuceneErrorKind::Parse { .. }));

  let error = assert_wildcard_query_equals("?Term", "?term", false)
    .expect_err("leading wildcard should produce a parse error");
  assert!(matches!(error.kind(), LuceneErrorKind::Parse { .. }));

  // Allow suffix queries.
  assert_wildcard_query_equals("*Term", "*term", true)?;
  assert_wildcard_query_equals("?Term", "?term", true)?;
  Ok(())
}

#[test]
fn test_leading_wildcard_type() -> Result<()> {
  let mut qp = get_parser(None)?;
  qp.base_mut().set_allow_leading_wildcard(true);
  assert!(matches!(
    qp.parse("t*erm*")?,
    Query::MultiTermQuery(MultiTermQuerySet::Wildcard(_))
  ));
  assert!(matches!(
    qp.parse("?term*")?,
    Query::MultiTermQuery(MultiTermQuerySet::Wildcard(_))
  ));
  assert!(matches!(
    qp.parse("*term*")?,
    Query::MultiTermQuery(MultiTermQuerySet::Wildcard(_))
  ));
  Ok(())
}

// The shared test is empty. The classic parser runs these assertions
// in its own test_qpa with splitting on whitespace disabled.
// TODO: Re-enable the shared multi-word synonym checks when the flexible
// standard parser supports them. With QpTestAnalyzer, "term phrase term"
// should produce "term phrase1 phrase2 term" under the default OR operator.
// With AND and the default field "field", expect "+term +phrase1 +phrase2 +term".
#[test]
fn test_qpa() {}

#[test]
fn test_range() -> Result<()> {
  assert_query_equals_with_analyzer("[ a TO z]", None, "[a TO z]")?;
  assert_query_equals_with_analyzer("[ a TO z}", None, "[a TO z}")?;
  assert_query_equals_with_analyzer("{ a TO z]", None, "{a TO z]")?;

  let expected = TermRangeQuery::new_string_range_with_rewrite(
    FIELD,
    Some("a"),
    Some("z"),
    true,
    true,
    ConstantScoreBlendedRewrite,
  )?;
  assert_eq!(expected.to_query(), get_parser(None)?.parse("[ a TO z]")?);

  let mut custom_rewrite = get_parser(Some(Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    SIMPLE.clone(),
    true,
  ))))?;
  custom_rewrite
    .base_mut()
    .set_multi_term_rewrite_method(ScoringBooleanRewrite);
  let expected = TermRangeQuery::new_string_range_with_rewrite(
    FIELD,
    Some("a"),
    Some("z"),
    true,
    true,
    ScoringBooleanRewrite,
  )?;
  assert_eq!(expected.to_query(), custom_rewrite.parse("[ a TO z]")?);

  // test open ranges
  assert_query_equals_with_analyzer("[ a TO * ]", None, "[a TO *]")?;
  assert_query_equals_with_analyzer("[ * TO z ]", None, "[* TO z]")?;
  assert_query_equals_with_analyzer("[ * TO * ]", None, "[* TO *]")?;

  // mixing exclude and include bounds
  assert_query_equals_with_analyzer("{ a TO z ]", None, "{a TO z]")?;
  assert_query_equals_with_analyzer("[ a TO z }", None, "[a TO z}")?;
  assert_query_equals_with_analyzer("{ a TO * ]", None, "{a TO *]")?;
  assert_query_equals_with_analyzer("[ * TO z }", None, "[* TO z}")?;

  assert_query_equals_with_analyzer("[ a TO z ]", None, "[a TO z]")?;
  assert_query_equals_with_analyzer("{ a TO z}", None, "{a TO z}")?;
  assert_query_equals_with_analyzer("{ a TO z }", None, "{a TO z}")?;
  assert_query_equals_with_analyzer("{ a TO z }^2.0", None, "({a TO z})^2.0")?;
  assert_query_equals_with_analyzer("[ a TO z] OR bar", None, "[a TO z] bar")?;
  assert_query_equals_with_analyzer("[ a TO z] AND bar", None, "+[a TO z] +bar")?;
  assert_query_equals_with_analyzer("( bar blar { a TO z}) ", None, "bar blar {a TO z}")?;
  assert_query_equals_with_analyzer(
    "gack ( bar blar { a TO z}) ",
    None,
    "gack (bar blar {a TO z})",
  )?;

  assert_query_equals_with_analyzer("[* TO Z]", None, "[* TO z]")?;
  assert_query_equals_with_analyzer("[A TO *]", None, "[a TO *]")?;
  assert_query_equals_with_analyzer("[* TO *]", None, "[* TO *]")?;
  Ok(())
}

#[test]
fn test_range_with_phrase() -> Result<()> {
  assert_query_equals_with_analyzer("[\\* TO \"*\"]", None, "[\\* TO \\*]")?;
  assert_query_equals_with_analyzer("[\"*\" TO *]", None, "[\\* TO *]")?;
  Ok(())
}

#[test]
fn test_range_query_endpoint_to() -> Result<()> {
  let a: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::new(&mut random()));
  assert_query_equals_with_analyzer("[to TO to]", Some(a.clone()), "[to TO to]")?;
  assert_query_equals_with_analyzer("[to TO TO]", Some(a.clone()), "[to TO to]")?;
  assert_query_equals_with_analyzer("[TO TO to]", Some(a.clone()), "[to TO to]")?;
  assert_query_equals_with_analyzer("[TO TO TO]", Some(a.clone()), "[to TO to]")?;

  assert_query_equals_with_analyzer("[\"TO\" TO \"TO\"]", Some(a.clone()), "[to TO to]")?;
  assert_query_equals_with_analyzer("[\"TO\" TO TO]", Some(a.clone()), "[to TO to]")?;
  assert_query_equals_with_analyzer("[TO TO \"TO\"]", Some(a.clone()), "[to TO to]")?;

  assert_query_equals_with_analyzer("[to TO xx]", Some(a.clone()), "[to TO xx]")?;
  assert_query_equals_with_analyzer("[\"TO\" TO xx]", Some(a.clone()), "[to TO xx]")?;
  assert_query_equals_with_analyzer("[TO TO xx]", Some(a.clone()), "[to TO xx]")?;

  assert_query_equals_with_analyzer("[xx TO to]", Some(a.clone()), "[xx TO to]")?;
  assert_query_equals_with_analyzer("[xx TO \"TO\"]", Some(a.clone()), "[xx TO to]")?;
  assert_query_equals_with_analyzer("[xx TO TO]", Some(a.clone()), "[xx TO to]")?;
  Ok(())
}

#[test]
fn test_range_query_requires_to() -> Result<()> {
  let a: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::new(&mut random()));

  assert_query_equals_with_analyzer("{A TO B}", Some(a.clone()), "{a TO b}")?;
  assert_query_equals_with_analyzer("[A TO B}", Some(a.clone()), "[a TO b}")?;
  assert_query_equals_with_analyzer("{A TO B]", Some(a.clone()), "{a TO b]")?;
  assert_query_equals_with_analyzer("[A TO B]", Some(a.clone()), "[a TO b]")?;

  // " TO " is required between range endpoints

  assert_parse_exception("{A B}")?;
  assert_parse_exception("[A B}")?;
  assert_parse_exception("{A B]")?;
  assert_parse_exception("[A B]")?;

  assert_parse_exception("{TO B}")?;
  assert_parse_exception("[TO B}")?;
  assert_parse_exception("{TO B]")?;
  assert_parse_exception("[TO B]")?;

  assert_parse_exception("{A TO}")?;
  assert_parse_exception("[A TO}")?;
  assert_parse_exception("{A TO]")?;
  assert_parse_exception("[A TO]")?;
  Ok(())
}

const SHORT_DATE_FORMAT: &str = "%-m/%-d/%y";

fn escape_date_string(date: &str) -> String {
  if date.contains(' ') {
    format!("\"{date}\"")
  } else {
    date.to_owned()
  }
}

/// Converts a localized short date to test DateTools support.
fn get_date(date: &str, resolution: Resolution) -> Result<String> {
  // Use the same short-date pattern as the parser configuration below.
  let date = NaiveDate::parse_from_str(date, SHORT_DATE_FORMAT).expect("valid short test date");
  let midnight = date.and_hms_opt(0, 0, 0).expect("valid midnight");
  let local_date = Local
    .from_local_datetime(&midnight)
    .latest()
    .expect("test date exists in the local timezone");
  DateTools::date_to_string(local_date.to_utc(), resolution)
}

/// Formats a date for the DateTools tests.
fn get_localized_date(year: i32, month: u32, day: u32) -> String {
  // The test data numbers months from zero. NaiveDate starts at one.
  NaiveDate::from_ymd_opt(year, month + 1, day)
    .expect("valid test date")
    .format(SHORT_DATE_FORMAT)
    .to_string()
}

#[test]
fn test_date_range() -> Result<()> {
  // Use the same short-date pattern and local time zone for both endpoints.
  let start_date = get_localized_date(2002, 1, 1);
  let end_date = get_localized_date(2002, 1, 4);
  let end_date_expected = NaiveDate::from_ymd_opt(2002, 2, 4)
    .expect("valid test date")
    .and_hms_milli_opt(23, 59, 59, 999)
    .expect("valid end of day");
  let end_date_expected = Local
    .from_local_datetime(&end_date_expected)
    .latest()
    .expect("test date exists in the local timezone");
  let default_field = "default";
  let month_field = "month";
  let hour_field = "hour";
  let a = Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    SIMPLE.clone(),
    true,
  ));
  let mut qp = get_parser(Some(a))?;

  // Keep a supported short date format and use the local time zone for dates.
  qp.base_mut().set_locale(Locale("en-US".to_owned()));
  qp.base_mut().set_time_zone(TimeZone("local".to_owned()));

  // Set a field-specific date resolution.
  qp.base_mut()
    .set_field_date_resolution(month_field, Resolution::Month);
  // Set the default date resolution to millisecond.
  qp.base_mut().set_date_resolution(Resolution::Millisecond);
  // Set a second field-specific date resolution.
  qp.base_mut()
    .set_field_date_resolution(hour_field, Resolution::Hour);

  // A field with no specific resolution uses the default.
  assert_date_range_query_equals(
    &qp,
    default_field,
    &start_date,
    &end_date,
    &end_date_expected,
    Resolution::Millisecond,
  )?;
  // These fields use their own resolutions.
  assert_date_range_query_equals(
    &qp,
    month_field,
    &start_date,
    &end_date,
    &end_date_expected,
    Resolution::Month,
  )?;
  assert_date_range_query_equals(
    &qp,
    hour_field,
    &start_date,
    &end_date,
    &end_date_expected,
    Resolution::Hour,
  )?;
  Ok(())
}

fn assert_date_range_query_equals(
  qp: &QueryParser,
  field: &str,
  start_date: &str,
  end_date: &str,
  end_date_inclusive: &DateTime<Local>,
  resolution: Resolution,
) -> Result<()> {
  let query = format!(
    "{field}:[{} TO {}]",
    escape_date_string(start_date),
    escape_date_string(end_date),
  );
  let expected = format!(
    "[{} TO {}]",
    get_date(start_date, resolution)?,
    DateTools::date_to_string(end_date_inclusive.to_utc(), resolution)?,
  );
  assert_eq!(expected, qp.parse(&query)?.to_string(field)?, "{query:?}");

  let query = format!(
    "{field}:{{{} TO {}}}",
    escape_date_string(start_date),
    escape_date_string(end_date),
  );
  let expected = format!(
    "{{{} TO {}}}",
    get_date(start_date, resolution)?,
    get_date(end_date, resolution)?,
  );
  assert_eq!(expected, qp.parse(&query)?.to_string(field)?, "{query:?}");
  Ok(())
}

#[test]
fn test_escaped() -> Result<()> {
  let a: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    false,
  ));

  // These escape cases are disabled in Lucene's shared parser tests.
  // assert_query_equals_with_analyzer("\\[brackets", Some(a.clone()), "\\[brackets")?;
  // assert_query_equals_with_analyzer("\\[brackets", None, "brackets")?;
  // assert_query_equals_with_analyzer("\\\\", Some(a.clone()), "\\\\")?;
  // assert_query_equals_with_analyzer("\\+blah", Some(a.clone()), "\\+blah")?;
  // assert_query_equals_with_analyzer("\\(blah", Some(a.clone()), "\\(blah")?;
  // assert_query_equals_with_analyzer("\\-blah", Some(a.clone()), "\\-blah")?;
  // assert_query_equals_with_analyzer("\\!blah", Some(a.clone()), "\\!blah")?;
  // assert_query_equals_with_analyzer("\\{blah", Some(a.clone()), "\\{blah")?;
  // assert_query_equals_with_analyzer("\\}blah", Some(a.clone()), "\\}blah")?;
  // assert_query_equals_with_analyzer("\\:blah", Some(a.clone()), "\\:blah")?;
  // assert_query_equals_with_analyzer("\\^blah", Some(a.clone()), "\\^blah")?;
  // assert_query_equals_with_analyzer("\\[blah", Some(a.clone()), "\\[blah")?;
  // assert_query_equals_with_analyzer("\\]blah", Some(a.clone()), "\\]blah")?;
  // assert_query_equals_with_analyzer("\\\"blah", Some(a.clone()), "\\\"blah")?;
  // assert_query_equals_with_analyzer("\\(blah", Some(a.clone()), "\\(blah")?;
  // assert_query_equals_with_analyzer("\\)blah", Some(a.clone()), "\\)blah")?;
  // assert_query_equals_with_analyzer("\\~blah", Some(a.clone()), "\\~blah")?;
  // assert_query_equals_with_analyzer("\\*blah", Some(a.clone()), "\\*blah")?;
  // assert_query_equals_with_analyzer("\\?blah", Some(a.clone()), "\\?blah")?;
  // assert_query_equals_with_analyzer("foo \\&\\& bar", Some(a.clone()), "foo \\&\\& bar")?;
  // assert_query_equals_with_analyzer("foo \\|| bar", Some(a.clone()), "foo \\|| bar")?;
  // assert_query_equals_with_analyzer("foo \\AND bar", Some(a.clone()), "foo \\AND bar")?;

  assert_query_equals_with_analyzer("\\a", Some(a.clone()), "a")?;

  assert_query_equals_with_analyzer("a\\-b:c", Some(a.clone()), "a-b:c")?;
  assert_query_equals_with_analyzer("a\\+b:c", Some(a.clone()), "a+b:c")?;
  assert_query_equals_with_analyzer("a\\:b:c", Some(a.clone()), "a:b:c")?;
  assert_query_equals_with_analyzer("a\\\\b:c", Some(a.clone()), "a\\b:c")?;

  assert_query_equals_with_analyzer("a:b\\-c", Some(a.clone()), "a:b-c")?;
  assert_query_equals_with_analyzer("a:b\\+c", Some(a.clone()), "a:b+c")?;
  assert_query_equals_with_analyzer("a:b\\:c", Some(a.clone()), "a:b:c")?;
  assert_query_equals_with_analyzer("a:b\\\\c", Some(a.clone()), "a:b\\c")?;

  assert_query_equals_with_analyzer("a:b\\-c*", Some(a.clone()), "a:b-c*")?;
  assert_query_equals_with_analyzer("a:b\\+c*", Some(a.clone()), "a:b+c*")?;
  assert_query_equals_with_analyzer("a:b\\:c*", Some(a.clone()), "a:b:c*")?;

  assert_query_equals_with_analyzer("a:b\\\\c*", Some(a.clone()), "a:b\\c*")?;

  assert_query_equals_with_analyzer("a:b\\-c~", Some(a.clone()), "a:b-c~2")?;
  assert_query_equals_with_analyzer("a:b\\+c~", Some(a.clone()), "a:b+c~2")?;
  assert_query_equals_with_analyzer("a:b\\:c~", Some(a.clone()), "a:b:c~2")?;
  assert_query_equals_with_analyzer("a:b\\\\c~", Some(a.clone()), "a:b\\c~2")?;

  assert_query_equals_with_analyzer("[ a\\- TO a\\+ ]", None, "[a- TO a+]")?;
  assert_query_equals_with_analyzer("[ a\\: TO a\\~ ]", None, "[a: TO a~]")?;
  assert_query_equals_with_analyzer("[ a\\\\ TO a\\* ]", None, "[a\\ TO a*]")?;

  assert_query_equals_with_analyzer(
    "[\"c\\:\\\\temp\\\\\\~foo0.txt\" TO \"c\\:\\\\temp\\\\\\~foo9.txt\"]",
    Some(a.clone()),
    "[c:\\temp\\~foo0.txt TO c:\\temp\\~foo9.txt]",
  )?;

  assert_query_equals_with_analyzer("a\\\\\\+b", Some(a.clone()), "a\\+b")?;

  assert_query_equals_with_analyzer("a \\\"b c\\\" d", Some(a.clone()), "a \"b c\" d")?;
  assert_query_equals_with_analyzer("\"a \\\"b c\\\" d\"", Some(a.clone()), "\"a \"b c\" d\"")?;
  assert_query_equals_with_analyzer("\"a \\+b c d\"", Some(a.clone()), "\"a +b c d\"")?;

  assert_query_equals_with_analyzer(
    "c\\:\\\\temp\\\\\\~foo.txt",
    Some(a.clone()),
    "c:\\temp\\~foo.txt",
  )?;

  assert_parse_exception("XY\\")?; // there must be a character after the escape char

  // test unicode escaping
  assert_query_equals_with_analyzer("a\\u0062c", Some(a.clone()), "abc")?;
  assert_query_equals_with_analyzer("XY\\u005a", Some(a.clone()), "XYZ")?;
  assert_query_equals_with_analyzer("XY\\u005A", Some(a.clone()), "XYZ")?;
  assert_query_equals_with_analyzer(
    "\"a \\\\\\u0028\\u0062\\\" c\"",
    Some(a.clone()),
    "\"a \\(b\" c\"",
  )?;

  assert_parse_exception("XY\\u005G")?; // test non-hex character in escaped unicode sequence
  assert_parse_exception("XY\\u005")?; // test incomplete escaped unicode sequence

  // Tests bug LUCENE-800
  assert_query_equals_with_analyzer(
    "(item:\\\\ item:ABCD\\\\)",
    Some(a.clone()),
    "item:\\ item:ABCD\\",
  )?;
  assert_parse_exception("(item:\\\\ item:ABCD\\\\))")?; // unmatched closing parenthesis
  assert_query_equals_with_analyzer("\\*", Some(a.clone()), "*")?;
  assert_query_equals_with_analyzer("\\\\", Some(a.clone()), "\\")?; // escaped backslash

  assert_parse_exception("\\")?; // a backslash must always be escaped

  // LUCENE-1189
  assert_query_equals_with_analyzer("(\"a\\\\\") or (\"b\")", Some(a.clone()), "a\\ or b")?;
  Ok(())
}

#[test]
fn test_escaped_vs_question_mark_as_wildcard() -> Result<()> {
  let a: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    false,
  ));
  assert_query_equals_with_analyzer(r"a:b\-?c", Some(Arc::clone(&a)), r"a:b\-?c")?;
  assert_query_equals_with_analyzer(r"a:b\+?c", Some(Arc::clone(&a)), r"a:b\+?c")?;
  assert_query_equals_with_analyzer(r"a:b\:?c", Some(Arc::clone(&a)), r"a:b\:?c")?;

  assert_query_equals_with_analyzer(r"a:b\\?c", Some(a), r"a:b\\?c")?;
  Ok(())
}

#[test]
fn test_query_string_escaping() {
  assert_escaped_query_equals("a-b:c", r"a\-b\:c");
  assert_escaped_query_equals("a+b:c", r"a\+b\:c");
  assert_escaped_query_equals("a:b:c", r"a\:b\:c");
  assert_escaped_query_equals(r"a\b:c", r"a\\b\:c");

  assert_escaped_query_equals("a:b-c", r"a\:b\-c");
  assert_escaped_query_equals("a:b+c", r"a\:b\+c");
  assert_escaped_query_equals("a:b:c", r"a\:b\:c");
  assert_escaped_query_equals(r"a:b\c", r"a\:b\\c");

  assert_escaped_query_equals("a:b-c*", r"a\:b\-c\*");
  assert_escaped_query_equals("a:b+c*", r"a\:b\+c\*");
  assert_escaped_query_equals("a:b:c*", r"a\:b\:c\*");

  assert_escaped_query_equals(r"a:b\\c*", r"a\:b\\\\c\*");

  assert_escaped_query_equals("a:b-?c", r"a\:b\-\?c");
  assert_escaped_query_equals("a:b+?c", r"a\:b\+\?c");
  assert_escaped_query_equals("a:b:?c", r"a\:b\:\?c");

  assert_escaped_query_equals("a:b?c", r"a\:b\?c");

  assert_escaped_query_equals("a:b-c~", r"a\:b\-c\~");
  assert_escaped_query_equals("a:b+c~", r"a\:b\+c\~");
  assert_escaped_query_equals("a:b:c~", r"a\:b\:c\~");
  assert_escaped_query_equals(r"a:b\c~", r"a\:b\\c\~");

  assert_escaped_query_equals("[ a - TO a+ ]", r"\[ a \- TO a\+ \]");
  assert_escaped_query_equals("[ a : TO a~ ]", r"\[ a \: TO a\~ \]");
  assert_escaped_query_equals(r"[ a\ TO a* ]", r"\[ a\\ TO a\* \]");

  // LUCENE-881
  assert_escaped_query_equals("|| abc ||", r"\|\| abc \|\|");
  assert_escaped_query_equals("&& abc &&", r"\&\& abc \&\&");
}

#[test]
fn test_tab_newline_carriage_return() -> Result<()> {
  assert_query_equals_doa("+weltbank +worlbank", "+weltbank +worlbank")?;

  assert_query_equals_doa("+weltbank\n+worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \n+worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \n +worlbank", "+weltbank +worlbank")?;

  assert_query_equals_doa("+weltbank\r+worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \r+worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \r +worlbank", "+weltbank +worlbank")?;

  assert_query_equals_doa("+weltbank\r\n+worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \r\n+worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \r\n +worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \r \n +worlbank", "+weltbank +worlbank")?;

  assert_query_equals_doa("+weltbank\t+worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \t+worlbank", "+weltbank +worlbank")?;
  assert_query_equals_doa("weltbank \t +worlbank", "+weltbank +worlbank")?;
  Ok(())
}

#[test]
fn test_simple_dao() -> Result<()> {
  assert_query_equals_doa("term term term", "+term +term +term")?;
  assert_query_equals_doa("term +term term", "+term +term +term")?;
  assert_query_equals_doa("term term +term", "+term +term +term")?;
  assert_query_equals_doa("term +term +term", "+term +term +term")?;
  assert_query_equals_doa("-term term term", "-term +term +term")?;
  Ok(())
}

#[test]
fn test_boost() -> Result<()> {
  let stop_words = CharacterRunAutomaton::new(Automata::make_string("on")?)?;
  let one_stop_analyzer = Arc::new(MockAnalyzer::with_filter(
    &mut random(),
    SIMPLE.clone(),
    true,
    stop_words,
  ));
  let qp = get_parser(Some(one_stop_analyzer))?;
  let _ = qp.parse("on^1.0")?;
  let Query::Boost(q) = qp.parse("\"hello\"^2.0")? else {
    panic!("expected a boosted phrase query");
  };
  assert!((q.get_boost() - 2.0).abs() <= 0.5);
  let Query::Boost(q) = qp.parse("hello^2.0")? else {
    panic!("expected a boosted term query");
  };
  assert!((q.get_boost() - 2.0).abs() <= 0.5);
  let _ = qp.parse("\"on\"^1.0")?;

  let a2 = Arc::new(MockAnalyzer::with_filter(
    &mut random(),
    SIMPLE.clone(),
    true,
    ENGLISH_STOPSET.clone(),
  ));
  let qp2 = get_parser(Some(a2))?;
  let q = qp2.parse("the^3")?;
  // Removing the stop word "the" leaves a query that matches no documents, with no boost wrapper.
  assert_match_no_docs_query(&q);
  assert!(!matches!(q, Query::Boost(_)));
  Ok(())
}

fn assert_parse_exception(query: &str) -> Result<()> {
  assert_parse_exception_with_analyzer(query, None)
}

fn assert_parse_exception_with_analyzer(
  query: &str,
  analyzer: Option<Arc<dyn Analyzer>>,
) -> Result<()> {
  let error = get_parser(analyzer)?.parse(query).expect_err(query);
  assert!(
    matches!(error.kind(), LuceneErrorKind::Parse { .. }),
    "{query:?}: {error:?}"
  );
  Ok(())
}

#[test]
fn test_exception() -> Result<()> {
  assert_parse_exception("\"some phrase")?;
  assert_parse_exception("(foo bar")?;
  assert_parse_exception("foo bar))")?;
  assert_parse_exception("field:term:with:colon some more terms")?;
  assert_parse_exception("(sub query)^5.0^2.0 plus more")?;
  assert_parse_exception("secret AND illegal) AND access:confidential")?;
  Ok(())
}

#[test]
fn test_boolean_query() -> Result<()> {
  let original_max_clauses = get_max_clause_count();
  set_max_clause_count(2)?;
  let pure_whitespace_analyzer = Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    false,
  ));
  let result = get_parser(Some(pure_whitespace_analyzer)).and_then(|qp| qp.parse("one two three"));
  set_max_clause_count(original_max_clauses)?;
  let error = result.expect_err("one two three");
  assert!(matches!(error.kind(), LuceneErrorKind::Parse { .. }));
  Ok(())
}

/// This test differs from TestPrecedenceQueryParser.
#[test]
fn test_precedence() -> Result<()> {
  let qp = get_parser(Some(Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    false,
  ))))?;
  let query1 = qp.parse("A AND B OR C AND D")?;
  let query2 = qp.parse("+A +B +C +D")?;
  assert_eq!(query1, query2);
  Ok(())
}

// TODO: Convert the disabled local date format test from DateField to DateUtil.
// In a temporary directory, open an IndexWriter with a case-sensitive
// whitespace MockAnalyzer. Add these two documents, then close the writer.
//   add_date_doc("a", 2005, 12, 2, 10, 15, 33, &writer)
//   add_date_doc("b", 2005, 12, 4, 22, 15, 0, &writer)
// With a read-only searcher on the directory, check these hit counts.
//   assert_hits(1, "[12/1/2005 TO 12/3/2005]", &searcher)
//   assert_hits(2, "[12/1/2005 TO 12/4/2005]", &searcher)
//   assert_hits(1, "[12/3/2005 TO 12/4/2005]", &searcher)
//   assert_hits(1, "{12/1/2005 TO 12/3/2005}", &searcher)
//   assert_hits(1, "{12/1/2005 TO 12/4/2005}", &searcher)
//   assert_hits(0, "{12/3/2005 TO 12/4/2005}", &searcher)
// Close the searcher and directory.
//
// The add_date_doc helper stores the analyzed content in "f". It uses an
// English calendar with year, month - 1, day, hour, minute and second to
// build the timestamp. Store the DateField string in "date" as an
// untokenized field and add the document to the writer.

#[test]
fn test_parses_brackets_if_quoted() -> Result<()> {
  let a: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    false,
  ));

  assert_query_equals_with_analyzer(
    "[\"a[i]\" TO \"b[i]\"]",
    Some(Arc::clone(&a)),
    "[a[i] TO b[i]]",
  )?;
  assert_query_equals_with_analyzer(
    "{\"a[i]\" TO \"b[i]\"}",
    Some(Arc::clone(&a)),
    "{a[i] TO b[i]}",
  )?;
  assert_query_equals_with_analyzer(
    "[\"a[i]\" TO \"b[i]\"}",
    Some(Arc::clone(&a)),
    "[a[i] TO b[i]}",
  )?;
  assert_query_equals_with_analyzer(
    "{\"a[i]\" TO \"b[i]\"]",
    Some(Arc::clone(&a)),
    "{a[i] TO b[i]]",
  )?;

  assert_query_equals_with_analyzer(
    "[\"a[i\\]\" TO \"b[i\\]\"]",
    Some(Arc::clone(&a)),
    "[a[i] TO b[i]]",
  )?;
  assert_query_equals_with_analyzer(
    "[\"a\\[i\\]\" TO \"b\\[i\\]\"]",
    Some(Arc::clone(&a)),
    "[a[i] TO b[i]]",
  )?;

  assert_query_equals_with_analyzer(
    "[\"a[i][j]\" TO \"b[i][j]\"]",
    Some(a),
    "[a[i][j] TO b[i][j]]",
  )?;

  assert_query_equals_with_analyzer(
    "[ \"2024-01-01T01:01:01+01:00[Europe/Warsaw]\" TO \"2025-01-01T01:01:01+01:00[Europe/Warsaw]\" ]",
    None,
    "[2024-01-01t01:01:01+01:00[europe/warsaw] TO 2025-01-01t01:01:01+01:00[europe/warsaw]]",
  )?;

  // An unquoted closing bracket in a range term produces a parse error.
  assert_parse_exception("[a[i] TO b[i]]")?;
  assert_parse_exception("[a\\[i\\] TO b\\[i\\]]")?;
  Ok(())
}

// Implemented by the classic TestQueryParser.
#[test]
fn test_star_parsing() {}

#[test]
fn test_escaped_wildcard() -> Result<()> {
  let qp = get_parser(Some(Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    false,
  ))))?;
  let q = WildcardQuery::new(Term::from_text(FIELD, "foo\\?ba?r"))?;
  assert_eq!(q.to_query(), qp.parse("foo\\?ba?r")?);
  Ok(())
}

#[test]
fn test_regexps() -> Result<()> {
  let mut qp = get_parser(Some(Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    true,
  ))))?;
  let q = RegexpQuery::new(Term::from_text(FIELD, "[a-z][123]"))?;
  assert_eq!(q.to_query(), qp.parse("/[a-z][123]/")?);
  assert_eq!(q.to_query(), qp.parse("/[A-Z][123]/")?);
  assert_eq!(
    Query::from(BoostQuery::new(q.to_query(), 0.5)?),
    qp.parse("/[A-Z][123]/^0.5")?
  );

  let escaped = RegexpQuery::new(Term::from_text(FIELD, "[a-z]\\/[123]"))?;
  assert_eq!(escaped.to_query(), qp.parse("/[a-z]\\/[123]/")?);
  let escaped2 = RegexpQuery::new(Term::from_text(FIELD, "[a-z]\\*[123]"))?;
  assert_eq!(escaped2.to_query(), qp.parse("/[a-z]\\*[123]/")?);

  let mut complex = BooleanQueryBuilder::new();
  complex.add(
    RegexpQuery::new(Term::from_text(FIELD, "[a-z]\\/[123]"))?.to_query(),
    Occur::Must,
  )?;
  complex.add(
    TermQuery::new(Term::from_text("path", "/etc/init.d/")),
    Occur::Must,
  )?;
  complex.add(
    TermQuery::new(Term::from_text(FIELD, "/etc/init[.]d/lucene/")),
    Occur::Should,
  )?;
  assert_eq!(
    Query::from(complex.build()),
    qp.parse("/[a-z]\\/[123]/ AND path:\"/etc/init.d/\" OR \"/etc\\/init\\[.\\]d/lucene/\" ")?
  );

  let re = RegexpQuery::new(Term::from_text(FIELD, "http.*"))?;
  assert_eq!(re.to_query(), qp.parse("field:/http.*/")?);
  assert_eq!(re.to_query(), qp.parse("/http.*/")?);

  let re = RegexpQuery::new(Term::from_text(FIELD, "http~0.5"))?;
  assert_eq!(re.to_query(), qp.parse("field:/http~0.5/")?);
  assert_eq!(re.to_query(), qp.parse("/http~0.5/")?);

  let re = RegexpQuery::new(Term::from_text(FIELD, "boo"))?;
  assert_eq!(re.to_query(), qp.parse("field:/boo/")?);
  assert_eq!(re.to_query(), qp.parse("/boo/")?);

  assert_eq!(
    Query::from(TermQuery::new(Term::from_text(FIELD, "/boo/"))),
    qp.parse("\"/boo/\"")?
  );
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text(FIELD, "/boo/"))),
    qp.parse("\\/boo\\/")?
  );

  let mut two = BooleanQueryBuilder::new();
  two.add(
    RegexpQuery::new(Term::from_text(FIELD, "foo"))?.to_query(),
    Occur::Should,
  )?;
  two.add(
    RegexpQuery::new(Term::from_text(FIELD, "bar"))?.to_query(),
    Occur::Should,
  )?;
  let two = Query::from(two.build());
  assert_eq!(two, qp.parse("field:/foo/ field:/bar/")?);
  assert_eq!(two, qp.parse("/foo/ /bar/")?);

  qp.base_mut()
    .set_multi_term_rewrite_method(ScoringBooleanRewrite);
  let q = RegexpQuery::with_all(
    Term::from_text(FIELD, "[a-z][123]"),
    RegExp::ALL,
    0,
    &DefaultProvider,
    Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32,
    ScoringBooleanRewrite,
  )?;
  assert!(matches!(qp.parse("/[A-Z][123]/^0.5")?, Query::Boost(_)));
  let Query::Boost(boost) = qp.parse("/[A-Z][123]/^0.5")? else {
    panic!("expected a BoostQuery");
  };
  assert!(matches!(
    boost.get_query(),
    Query::MultiTermQuery(MultiTermQuerySet::Regexp(_))
  ));
  let Query::Boost(boost) = qp.parse("/[A-Z][123]/^0.5")? else {
    panic!("expected a BoostQuery");
  };
  let Query::MultiTermQuery(MultiTermQuerySet::Regexp(actual)) = boost.get_query() else {
    panic!("expected a RegexpQuery");
  };
  // RegexpQuery equality checks the rewrite method along with the automaton and term.
  assert_eq!(&q, actual);
  assert_eq!(
    Query::from(BoostQuery::new(q.to_query(), 0.5)?),
    qp.parse("/[A-Z][123]/^0.5")?
  );
  Ok(())
}

#[test]
fn test_stopwords() -> Result<()> {
  let stop_set = CharacterRunAutomaton::new(RegExp::from_string("the|foo")?.to_automaton()?)?;
  let qp = get_parser(Some(Arc::new(MockAnalyzer::with_filter(
    &mut random(),
    SIMPLE.clone(),
    true,
    stop_set,
  ))))?;
  let result = qp.parse("field:the OR field:foo")?;
  assert!(matches!(&result, Query::Boolean(_) | Query::MatchNoDocs(_)));
  if let Query::Boolean(q) = result {
    assert_eq!(0, q.clauses().len());
  }
  let result = qp.parse("field:woo OR field:the")?;
  assert!(matches!(result, Query::Term(_)));
  let result = qp.parse("(fieldX:xxxxx OR fieldy:xxxxxxxx)^2 AND (fieldx:the OR fieldy:foo)")?;
  let Query::Boost(boost) = result else {
    panic!("expected a BoostQuery");
  };
  let Query::Boolean(q) = boost.get_query() else {
    panic!("expected a BooleanQuery");
  };
  assert_eq!(2, q.clauses().len());
  Ok(())
}

#[test]
fn test_position_increment() -> Result<()> {
  let mut qp = get_parser(Some(Arc::new(MockAnalyzer::with_filter(
    &mut random(),
    SIMPLE.clone(),
    true,
    ENGLISH_STOPSET.clone(),
  ))))?;
  qp.base_mut().set_enable_position_increments(true);
  let qtxt = "\"the words in poisitions pos02578 are stopped in this phrasequery\"";
  // Stop words occupy positions 0, 2, 5, 7 and 8.
  let expected_positions = [1, 3, 4, 6, 9];
  let Query::Phrase(pq) = qp.parse(qtxt)? else {
    panic!("expected a PhraseQuery");
  };
  // println!("Query text: {qtxt}");
  // println!("Result: {pq}");
  let terms = pq.get_terms();
  let positions = pq.get_positions();
  for (i, term) in terms.iter().enumerate() {
    // println!("{i}. {term}  pos: {}", positions[i]);
    assert_eq!(
      expected_positions[i], positions[i],
      "term {i} = {term} has wrong term-position!"
    );
  }
  Ok(())
}

#[test]
fn test_match_all_docs() -> Result<()> {
  let qp = get_parser(Some(Arc::new(MockAnalyzer::with_automaton(
    &mut random(),
    WHITESPACE.clone(),
    false,
  ))))?;
  assert_eq!(Query::from(MatchAllDocsQuery::new()), qp.parse("*:*")?);
  assert_eq!(Query::from(MatchAllDocsQuery::new()), qp.parse("(*:*)")?);

  let Query::Boolean(bq) = qp.parse("+*:* -*:*")? else {
    panic!("expected a BooleanQuery");
  };
  assert_eq!(2, bq.clauses().len());
  for clause in bq.clauses() {
    assert!(matches!(clause.query, Query::MatchAllDocs(_)));
  }
  Ok(())
}

// LUCENE-2002. StandardAnalyzer's stop-word position increments and the
// query parser's position increments must agree by default. Exercise
// the same behavior with a mock analyzer using the English stop set.
#[test]
fn test_position_increments() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let a: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::with_filter(
    &mut random,
    SIMPLE.clone(),
    true,
    ENGLISH_STOPSET.clone(),
  ));
  let config =
    new_index_writer_config_with_analyzer(&mut random, AnalyzerEnum::Custom(Box::new(a.clone())))?;
  let w = IndexWriter::new(dir.clone(), config)?;
  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    FIELD,
    "the wizard of ozzy",
    Store::No,
    &mut HashMap::new(),
  )?);
  w.add_document(doc)?;
  let r = directory_reader::open_from_writer(&w)?;
  w.close()?;
  let s = new_searcher(&mut random, r)?;

  let q = get_parser(Some(a))?.parse("\"wizard of ozzy\"")?;
  assert_eq!(1, s.search(q, 1)?.total_hits.value());
  s.get_index_reader().close()?;
  dir.close()?;
  Ok(())
}

// Implemented by the classic TestQueryParser.
#[test]
fn test_new_field_query() {}

/// Prefixes terms with "collated" for the range test.
struct MockCollationFilter<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream> MockCollationFilter<T> {
  fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}

impl<T: TokenStream> Closeable for MockCollationFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream> TokenStream for MockCollationFilter<T> {
  type Attrs = T::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    if self.base.input.increment_token()? {
      let term_attribute = self.base.get_attribute_source_mut();
      let term: String = term_attribute.buffer()?[..term_attribute.length()?]
        .iter()
        .copied()
        .collect();
      term_attribute
        .set_empty()?
        .append_str(Some("collated"))?
        .append_str(Some(&term))?;
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream> TokenFilter for MockCollationFilter<T> {}

#[derive(Default)]
struct MockCollationAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for MockCollationAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::new(random());
    let stream = AnalyzerTokenStreams::Custom(Box::new(MockCollationFilter::new(tokenizer)));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn normalize_from_ts(
    &self,
    _field_name: &str,
    input: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> =
      Box::new(MockCollationFilter::new(MockLowerCaseFilter::new(input)));
    Ok(stream.into())
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MockCollationAnalyzer);

#[test]
fn test_collated_range() -> Result<()> {
  let qp = get_parser(Some(Arc::new(MockCollationAnalyzer::default())))?;
  let expected =
    TermRangeQuery::new_string_range(FIELD, Some("collatedabc"), Some("collateddef"), true, true)?;
  let actual = qp.parse("[abc TO def]")?;
  assert_eq!(expected.to_query(), actual);
  Ok(())
}

#[test]
fn test_distance_as_edits_parsing() -> Result<()> {
  let qp = get_parser(Some(Arc::new(MockAnalyzer::new(&mut random()))))?;
  let Query::MultiTermQuery(MultiTermQuerySet::Fuzzy(q)) = qp.parse("foobar~2")? else {
    panic!("expected a FuzzyQuery");
  };
  assert_eq!(2, q.get_max_edits());
  Ok(())
}

#[test]
fn test_phrase_query_to_string() -> Result<()> {
  let analyzer =
    MockAnalyzer::with_filter(&mut random(), SIMPLE.clone(), true, ENGLISH_STOPSET.clone());
  let mut qp = get_parser(Some(Arc::new(analyzer)))?;
  qp.base_mut().set_enable_position_increments(true);
  let Query::Phrase(q) = qp.parse("\"this hi this is a test is\"")? else {
    panic!("expected a PhraseQuery");
  };
  assert_eq!("field:\"? hi ? ? ? test\"", q.to_string("")?);
  Ok(())
}

#[test]
fn test_parse_wildcard_and_phrase_queries() -> Result<()> {
  let field = "content";
  let mut qp = QueryParser::new(field, MockAnalyzer::new(&mut random()));
  qp.base_mut().set_allow_leading_wildcard(true);

  let prefix_queries: [&[&str]; 3] = [
    &["a*", "ab*", "abc*"],
    &["h*", "hi*", "hij*", r"\\7*"],
    &["o*", "op*", "opq*", r"\\\\*"],
  ];

  let wildcard_queries = [
    ["*a*", "*ab*", "*abc**", "ab*e*", "*g?", "*f?1", "abc**"],
    ["*h*", "*hi*", "*hij**", "hi*k*", "*n?", "*m?1", "hij**"],
    ["*o*", "*op*", "*opq**", "op*q*", "*u?", "*t?1", "opq**"],
  ];

  // Test queries that must be prefix queries.
  for row in prefix_queries {
    for &query_string in row {
      let q = qp.parse(query_string)?;
      assert!(matches!(
        q,
        Query::MultiTermQuery(MultiTermQuerySet::Prefix(_))
      ));
    }
  }

  // Test queries that must be wildcard queries.
  for row in wildcard_queries {
    for qtxt in row {
      let q = qp.parse(qtxt)?;
      assert!(matches!(
        q,
        Query::MultiTermQuery(MultiTermQuerySet::Wildcard(_))
      ));
    }
  }
  Ok(())
}

#[test]
fn test_phrase_query_position_increments() -> Result<()> {
  let stop_stop_list =
    CharacterRunAutomaton::new(RegExp::from_string("[sS][tT][oO][pP]")?.to_automaton()?)?;
  let mut qp = get_parser(Some(Arc::new(MockAnalyzer::with_filter(
    &mut random(),
    WHITESPACE.clone(),
    false,
    stop_stop_list,
  ))))?;
  qp.base_mut().set_enable_position_increments(true);

  let mut phrase_query = PhraseQueryBuilder::new();
  phrase_query.add_term(Term::from_text(FIELD, "1"))?;
  phrase_query.add(Term::from_text(FIELD, "2"), 2)?;
  assert_eq!(
    Query::from(phrase_query.build()?),
    qp.parse("\"1 stop 2\"")?
  );
  Ok(())
}

#[test]
fn test_match_all_query_parsing() -> Result<()> {
  // Test simple parsing of MatchAllDocsQuery.
  let qp = QueryParser::new("key", MockAnalyzer::new(&mut random()));
  let query = Query::from(MatchAllDocsQuery::new());
  assert_eq!(query, qp.parse(&query.to_string("")?)?);

  // Test parsing with a non-default boost.
  let query = Query::from(BoostQuery::new(MatchAllDocsQuery::new(), 2.3)?);
  assert_eq!(query, qp.parse(&query.to_string("")?)?);
  Ok(())
}

#[test]
fn test_nested_and_clauses_foo() -> Result<()> {
  let query = "(field1:[1 TO *] AND field1:[* TO 2]) AND field2:(z)";
  let mut q = BooleanQueryBuilder::new();
  let mut bq = BooleanQueryBuilder::new();
  bq.add(
    TermRangeQuery::new_string_range("field1", Some("1"), None::<&str>, true, true)?.to_query(),
    Occur::Must,
  )?;
  bq.add(
    TermRangeQuery::new_string_range("field1", None::<&str>, Some("2"), true, true)?.to_query(),
    Occur::Must,
  )?;
  q.add(bq.build(), Occur::Must)?;
  q.add(TermQuery::new(Term::from_text("field2", "z")), Occur::Must)?;
  let qp = get_parser(Some(Arc::new(MockAnalyzer::new(&mut random()))))?;
  assert_eq!(Query::from(q.build()), qp.parse(query)?);
  Ok(())
}
