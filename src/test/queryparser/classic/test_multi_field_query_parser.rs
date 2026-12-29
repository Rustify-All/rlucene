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

use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::reader::{Reader, ReaderEnum, StringReader};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::multi_term_query::MultiTermQuery;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::regexp_query::RegexpQuery;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::queryparser::classic::multi_field_query_parser::MultiFieldQueryParser;
use crate::queryparser::classic::query_parser_base::{
  ClassicQueryParser, Operator, QueryParserBase,
};
use crate::test::queryparser::util::query_parser_test_base::QpTestAnalyzer;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_synonym_filter::MockSynonymFilter;
use crate::test_framework::core::analysis::mock_tokenizer::MockTokenizer;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_searcher, new_text_field, random,
};
/// Tests the query parser with multiple fields.
#[allow(dead_code)] // for quick search
struct TestMultiFieldQueryParser;
/// Checks stop words with the parser instance and the associated function
/// that takes one query string and a list of fields.
#[test]
fn test_stopwords_parsing() -> Result<()> {
  assert_stop_query_equals("one", "b:one t:one")?;
  assert_stop_query_equals("one stop", "b:one t:one")?;
  assert_stop_query_equals("one (stop)", "b:one t:one")?;
  assert_stop_query_equals("one ((stop))", "b:one t:one")?;
  assert_stop_query_equals("stop", "")?;
  assert_stop_query_equals("(stop)", "")?;
  assert_stop_query_equals("((stop))", "")?;
  Ok(())
}

// Verifies parsing with a stopword analyzer.
fn assert_stop_query_equals(query_text: &str, expected: &str) -> Result<()> {
  let fields = ["b", "t"];
  let occur = [Occur::Should, Occur::Should];
  let analyzer: Arc<dyn Analyzer> = Arc::new(QpTestAnalyzer::new());
  let mfqp = MultiFieldQueryParser::new(fields, AnalyzerEnum::Custom(Box::new(analyzer.clone())));

  let q = mfqp.parse(query_text)?;
  assert_eq!(expected, q.to_string("")?);

  let q = MultiFieldQueryParser::parse_with_flags(query_text, &fields, &occur, &analyzer)?;
  assert_eq!(expected, q.to_string("")?);
  Ok(())
}

#[test]
fn test_simple() -> Result<()> {
  let fields = ["b", "t"];
  let mut mfqp = MultiFieldQueryParser::new(fields, MockAnalyzer::new(&mut random()));

  let q = mfqp.parse("one")?;
  assert_eq!("b:one t:one", q.to_string("")?);

  let q = mfqp.parse("one two")?;
  assert_eq!("(b:one t:one) (b:two t:two)", q.to_string("")?);

  let q = mfqp.parse("+one +two")?;
  assert_eq!("+(b:one t:one) +(b:two t:two)", q.to_string("")?);

  let q = mfqp.parse("+one -two -three")?;
  assert_eq!(
    "+(b:one t:one) -(b:two t:two) -(b:three t:three)",
    q.to_string("")?
  );

  let q = mfqp.parse("one^2 two")?;
  assert_eq!("(b:one t:one)^2.0 (b:two t:two)", q.to_string("")?);

  let q = mfqp.parse("one~ two")?;
  assert_eq!("(b:one~2 t:one~2) (b:two t:two)", q.to_string("")?);

  let q = mfqp.parse("one~0.8 two^2")?;
  assert_eq!("(b:one~0 t:one~0) (b:two t:two)^2.0", q.to_string("")?);

  let q = mfqp.parse("one* two*")?;
  assert_eq!("(b:one* t:one*) (b:two* t:two*)", q.to_string("")?);

  let q = mfqp.parse("[a TO c] two")?;
  assert_eq!("(b:[a TO c] t:[a TO c]) (b:two t:two)", q.to_string("")?);

  let q = mfqp.parse("w?ldcard")?;
  assert_eq!("b:w?ldcard t:w?ldcard", q.to_string("")?);

  let q = mfqp.parse("\"foo bar\"")?;
  assert_eq!("b:\"foo bar\" t:\"foo bar\"", q.to_string("")?);

  let q = mfqp.parse("\"aa bb cc\" \"dd ee\"")?;
  assert_eq!(
    "(b:\"aa bb cc\" t:\"aa bb cc\") (b:\"dd ee\" t:\"dd ee\")",
    q.to_string("")?
  );

  let q = mfqp.parse("\"foo bar\"~4")?;
  assert_eq!("b:\"foo bar\"~4 t:\"foo bar\"~4", q.to_string("")?);

  // LUCENE-1213: MultiFieldQueryParser was ignoring slop when a phrase had a field.
  let q = mfqp.parse("b:\"foo bar\"~4")?;
  assert_eq!("b:\"foo bar\"~4", q.to_string("")?);

  // Terms with an explicit field retain that field.
  let q = mfqp.parse("one f:two")?;
  assert_eq!("(b:one t:one) f:two", q.to_string("")?);

  // AND mode.
  mfqp
    .base_mut()
    .set_default_operator(QueryParserBase::AND_OPERATOR);
  let q = mfqp.parse("one two")?;
  assert_eq!("+(b:one t:one) +(b:two t:two)", q.to_string("")?);
  let q = mfqp.parse("\"aa bb cc\" \"dd ee\"")?;
  assert_eq!(
    "+(b:\"aa bb cc\" t:\"aa bb cc\") +(b:\"dd ee\" t:\"dd ee\")",
    q.to_string("")?
  );
  Ok(())
}

#[test]
fn test_boosts_simple() -> Result<()> {
  let boosts = HashMap::from([("b".to_string(), 5.0), ("t".to_string(), 10.0)]);
  let fields = ["b", "t"];
  let mfqp = MultiFieldQueryParser::with_boosts(fields, MockAnalyzer::new(&mut random()), boosts);

  // Check a single term.
  let q = mfqp.parse("one")?;
  assert_eq!("(b:one)^5.0 (t:one)^10.0", q.to_string("")?);

  // Check AND.
  let q = mfqp.parse("one AND two")?;
  assert_eq!(
    "+((b:one)^5.0 (t:one)^10.0) +((b:two)^5.0 (t:two)^10.0)",
    q.to_string("")?
  );

  // Check OR.
  let q = mfqp.parse("one OR two")?;
  assert_eq!(
    "((b:one)^5.0 (t:one)^10.0) ((b:two)^5.0 (t:two)^10.0)",
    q.to_string("")?
  );

  // Check AND with an explicit field.
  let q = mfqp.parse("one AND two AND foo:test")?;
  assert_eq!(
    "+((b:one)^5.0 (t:one)^10.0) +((b:two)^5.0 (t:two)^10.0) +foo:test",
    q.to_string("")?
  );

  // Check boost with slop.
  // See https://github.com/apache/lucene/issues/12195
  let q = mfqp.parse("\"one two\"~2")?;
  assert_eq!(
    "(b:\"one two\"~2)^5.0 (t:\"one two\"~2)^10.0",
    q.to_string("")?
  );

  // Check boost with a fuzzy query.
  let q = mfqp.parse("one~")?;
  assert_eq!("(b:one~2)^5.0 (t:one~2)^10.0", q.to_string("")?);

  // Check boost with a prefix query.
  let q = mfqp.parse("one*")?;
  assert_eq!("(b:one*)^5.0 (t:one*)^10.0", q.to_string("")?);

  // Check boost with a wildcard query.
  let q = mfqp.parse("o?n*e")?;
  assert_eq!("(b:o?n*e)^5.0 (t:o?n*e)^10.0", q.to_string("")?);

  // Check boost with a regex query.
  let q = mfqp.parse("/[a-z][123]/")?;
  assert_eq!(
    "(b:/[a-z][123]/)^5.0 (t:/[a-z][123]/)^10.0",
    q.to_string("")?
  );

  // Check boost with a range query.
  let q = mfqp.parse("[one TO two]")?;
  assert_eq!(
    "(b:[one TO two])^5.0 (t:[one TO two])^10.0",
    q.to_string("")?
  );

  let q = mfqp.parse("one^3 AND two^4")?;
  assert_eq!(
    "+((b:one)^5.0 (t:one)^10.0)^3.0 +((b:two)^5.0 (t:two)^10.0)^4.0",
    q.to_string("")?
  );
  Ok(())
}

#[test]
fn test_static_method1() -> Result<()> {
  let fields = ["b", "t"];
  let queries = ["one", "two"];
  let q = MultiFieldQueryParser::parse(
    &queries,
    &fields,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("b:one t:two", q.to_string("")?);

  let queries2 = ["+one", "+two"];
  let q = MultiFieldQueryParser::parse(
    &queries2,
    &fields,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("(+b:one) (+t:two)", q.to_string("")?);

  let queries3 = ["one", "+two"];
  let q = MultiFieldQueryParser::parse(
    &queries3,
    &fields,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("b:one (+t:two)", q.to_string("")?);

  let queries4 = ["one +more", "+two"];
  let q = MultiFieldQueryParser::parse(
    &queries4,
    &fields,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("(b:one +b:more) (+t:two)", q.to_string("")?);

  let queries5 = ["blah"];
  // Expect an error because the query and field slices differ in length.
  let error = MultiFieldQueryParser::parse(
    &queries5,
    &fields,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )
  .expect_err("expected different array lengths to be rejected");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));

  // Check stop words with the associated function taking queries and fields.
  let stop_analyzer: Arc<dyn Analyzer> = Arc::new(QpTestAnalyzer::new());

  let queries6 = ["((+stop))", "+((stop))"];
  let q = MultiFieldQueryParser::parse(&queries6, &fields, &stop_analyzer)?;
  assert_eq!("", q.to_string("")?);

  let queries7 = ["one ((+stop)) +more", "+((stop)) +two"];
  let q = MultiFieldQueryParser::parse(&queries7, &fields, &stop_analyzer)?;
  assert_eq!("(b:one +b:more) (+t:two)", q.to_string("")?);
  Ok(())
}

#[test]
fn test_static_method2() -> Result<()> {
  let fields = ["b", "t"];
  let flags = [Occur::Must, Occur::MustNot];
  let q = MultiFieldQueryParser::parse_with_flags(
    "one",
    &fields,
    &flags,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("+b:one -t:one", q.to_string("")?);

  let q = MultiFieldQueryParser::parse_with_flags(
    "one two",
    &fields,
    &flags,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("+(b:one b:two) -(t:one t:two)", q.to_string("")?);

  let flags2 = [Occur::Must];
  // Expect an error because the fields and flags differ in length.
  let error = MultiFieldQueryParser::parse_with_flags(
    "blah",
    &fields,
    &flags2,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )
  .expect_err("expected different array lengths to be rejected");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

#[test]
fn test_static_method2_old() -> Result<()> {
  let fields = ["b", "t"];
  // Require a match in the first field and prohibit one in the second.
  let flags = [Occur::Must, Occur::MustNot];

  // Pass the fields, flags and a fresh mock analyzer with the query string.
  let q = MultiFieldQueryParser::parse_with_flags(
    "one",
    &fields,
    &flags,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("+b:one -t:one", q.to_string("")?);

  let q = MultiFieldQueryParser::parse_with_flags(
    "one two",
    &fields,
    &flags,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("+(b:one b:two) -(t:one t:two)", q.to_string("")?);

  let flags2 = [Occur::Must];
  // Expect an error because the fields and flags differ in length.
  let error = MultiFieldQueryParser::parse_with_flags(
    "blah",
    &fields,
    &flags2,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )
  .expect_err("expected different array lengths to be rejected");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

#[test]
fn test_static_method3() -> Result<()> {
  let queries = ["one", "two", "three"];
  let fields = ["f1", "f2", "f3"];
  let flags = [Occur::Must, Occur::MustNot, Occur::Should];
  let q = MultiFieldQueryParser::parse_queries_with_flags(
    &queries,
    &fields,
    &flags,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("+f1:one -f2:two f3:three", q.to_string("")?);

  let flags2 = [Occur::Must];
  // Expect an error because the flag count differs from the query and field counts.
  let error = MultiFieldQueryParser::parse_queries_with_flags(
    &queries,
    &fields,
    &flags2,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )
  .expect_err("expected different array lengths to be rejected");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

#[test]
fn test_static_method3_old() -> Result<()> {
  let queries = ["one", "two"];
  let fields = ["b", "t"];
  let flags = [Occur::Must, Occur::MustNot];
  let q = MultiFieldQueryParser::parse_queries_with_flags(
    &queries,
    &fields,
    &flags,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )?;
  assert_eq!("+b:one -t:two", q.to_string("")?);

  let flags2 = [Occur::Must];
  // Expect an error because the flag count differs from the query and field counts.
  let error = MultiFieldQueryParser::parse_queries_with_flags(
    &queries,
    &fields,
    &flags2,
    &Arc::new(MockAnalyzer::new(&mut random())),
  )
  .expect_err("expected different array lengths to be rejected");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

#[test]
fn test_analyzer_returning_null() -> Result<()> {
  let fields = ["f1", "f2", "f3"];
  let parser = MultiFieldQueryParser::new(
    fields,
    AnalyzerEnum::Custom(Box::new(AnalyzerReturningNull::new())),
  );
  let q = parser.parse("bla AND blo")?;
  assert_eq!("+(f2:bla f3:bla) +(f2:blo f3:blo)", q.to_string("")?);
  // These queries bypass tokenization and still use all three fields.
  let q = parser.parse("bla*")?;
  assert_eq!("f1:bla* f2:bla* f3:bla*", q.to_string("")?);
  let q = parser.parse("bla~")?;
  assert_eq!("f1:bla~2 f2:bla~2 f3:bla~2", q.to_string("")?);
  let q = parser.parse("[a TO c]")?;
  assert_eq!("f1:[a TO c] f2:[a TO c] f3:[a TO c]", q.to_string("")?);
  Ok(())
}

#[test]
fn test_stop_word_searching() -> Result<()> {
  let mut random = random();
  let analyzer: Arc<dyn Analyzer> = Arc::new(MockAnalyzer::new(&mut random));
  let ram_dir = new_directory_shared(&mut random)?;
  let config = new_index_writer_config_with_analyzer(
    &mut random,
    AnalyzerEnum::Custom(Box::new(analyzer.clone())),
  )?;
  let iw = IndexWriter::new(ram_dir.clone(), config)?;
  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    "body",
    "blah the footest blah",
    Store::No,
    &mut HashMap::new(),
  )?);
  iw.add_document(doc)?;
  iw.close()?;

  let mut mfqp = MultiFieldQueryParser::new(["body"], AnalyzerEnum::Custom(Box::new(analyzer)));
  mfqp.base_mut().set_default_operator(Operator::And);
  let q = mfqp.parse("the footest")?;
  let ir = directory_reader::open(ram_dir.clone())?;
  let searcher = new_searcher(&mut random, ir)?;
  let hits = searcher.search(q, 1000)?.score_docs;
  assert_eq!(1, hits.len());
  searcher.get_index_reader().close()?;
  ram_dir.close()?;
  Ok(())
}

/// Returns no tokens for field "f1".
struct AnalyzerReturningNull {
  std_analyzer: MockAnalyzer,
  stored_value: AnalyzerStoredValue,
}

impl AnalyzerReturningNull {
  fn new() -> Self {
    Self {
      std_analyzer: MockAnalyzer::new(&mut random()),
      stored_value: AnalyzerStoredValue::per_field(),
    }
  }
}

impl Analyzer for AnalyzerReturningNull {
  fn init_reader(&self, field_name: &str, mut reader: ReaderEnum) -> ReaderEnum {
    if field_name == "f1" {
      // Close the unused reader.
      let _ = reader.close();
      // An empty reader makes the tokenizer return no tokens.
      StringReader::new("").into()
    } else {
      reader
    }
  }

  fn create_components(&self, field_name: &str) -> Result<TokenStreamComponents> {
    self.std_analyzer.create_components(field_name)
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(AnalyzerReturningNull);

#[test]
fn test_simple_regex() -> Result<()> {
  let fields = ["a", "b"];
  let mfqp = MultiFieldQueryParser::new(fields, MockAnalyzer::new(&mut random()));

  let mut bq = BooleanQueryBuilder::new();
  bq.add(
    RegexpQuery::new(Term::from_text("a", "[a-z][123]"))?.to_query(),
    Occur::Should,
  )?;
  bq.add(
    RegexpQuery::new(Term::from_text("b", "[a-z][123]"))?.to_query(),
    Occur::Should,
  )?;
  assert_eq!(Query::from(bq.build()), mfqp.parse("/[a-z][123]/")?);
  Ok(())
}

/// Whitespace and lowercase analysis with the synonym pairs
/// `dogs` and `dog`, and `guinea pig` and `cavy`.
#[derive(Default)]
struct MockSynonymAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for MockSynonymAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::new(random());
    let stream = AnalyzerTokenStreams::Custom(Box::new(MockSynonymFilter::new(tokenizer)));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MockSynonymAnalyzer);

#[test]
fn test_synonyms() -> Result<()> {
  let fields = ["b", "t"];
  let mut parser = MultiFieldQueryParser::new(
    fields,
    AnalyzerEnum::Custom(Box::new(MockSynonymAnalyzer::default())),
  );
  let q = parser.parse("dogs")?;
  assert_eq!(
    "Synonym(b:dog b:dogs) Synonym(t:dog t:dogs)",
    q.to_string("")?
  );
  let q = parser.parse("guinea pig")?;
  assert!(!parser.get_split_on_whitespace());
  assert_eq!(
    "((+b:guinea +b:pig) b:cavy) ((+t:guinea +t:pig) t:cavy)",
    q.to_string("")?
  );
  parser.set_split_on_whitespace(true)?;
  let q = parser.parse("guinea pig")?;
  assert_eq!("(b:guinea t:guinea) (b:pig t:pig)", q.to_string("")?);
  Ok(())
}
