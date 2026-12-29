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
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::search::query::{Query, QueryBase};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queryparser::classic::query_parser::{QueryParser, QueryParserInput};
use crate::queryparser::classic::query_parser_base::{ClassicQueryParser, QueryParserBase};
use crate::queryparser::flexible::standard::common_query_parser_configuration::CommonQueryParserConfiguration;
use crate::test_framework::core::analysis::mock_tokenizer::MockTokenizer;
use crate::test_framework::core::search::asserting_query::AssertingQuery;
use crate::test_framework::core::util::lucene_test_case::random;

/// Tests how `QueryParser` handles analyzers that return more than one token
/// per position or tokens with a position increment greater than one.
#[allow(dead_code)] // for quick search
struct TestMultiAnalyzer;

#[test]
fn test_multi_analyzer() -> Result<()> {
  let mut qp = QueryParser::new("", AnalyzerEnum::Custom(Box::new(MultiAnalyzer::default())));

  // Trivial, no multiple tokens.
  assert_eq!("foo", qp.parse("foo")?.to_string("")?);
  assert_eq!("foo", qp.parse("\"foo\"")?.to_string("")?);
  assert_eq!("foo foobar", qp.parse("foo foobar")?.to_string("")?);
  assert_eq!("\"foo foobar\"", qp.parse("\"foo foobar\"")?.to_string("")?);
  assert_eq!(
    "\"foo foobar blah\"",
    qp.parse("\"foo foobar blah\"")?.to_string("")?
  );

  // Two tokens at the same position.
  assert_eq!(
    "Synonym(multi multi2) foo",
    qp.parse("multi foo")?.to_string("")?
  );
  assert_eq!(
    "foo Synonym(multi multi2)",
    qp.parse("foo multi")?.to_string("")?
  );
  assert_eq!(
    "Synonym(multi multi2) Synonym(multi multi2)",
    qp.parse("multi multi")?.to_string("")?
  );
  assert_eq!(
    "+(foo Synonym(multi multi2)) +(bar Synonym(multi multi2))",
    qp.parse("+(foo multi) +(bar multi)")?.to_string("")?
  );
  assert_eq!(
    "+(foo Synonym(multi multi2)) field:\"bar (multi multi2)\"",
    qp.parse("+(foo multi) field:\"bar multi\"")?
      .to_string("")?
  );

  // Phrases.
  assert_eq!(
    "\"(multi multi2) foo\"",
    qp.parse("\"multi foo\"")?.to_string("")?
  );
  assert_eq!(
    "\"foo (multi multi2)\"",
    qp.parse("\"foo multi\"")?.to_string("")?
  );
  assert_eq!(
    "\"foo (multi multi2) foobar (multi multi2)\"",
    qp.parse("\"foo multi foobar multi\"")?.to_string("")?
  );

  // Fields.
  assert_eq!(
    "Synonym(field:multi field:multi2) field:foo",
    qp.parse("field:multi field:foo")?.to_string("")?
  );
  assert_eq!(
    "field:\"(multi multi2) foo\"",
    qp.parse("field:\"multi foo\"")?.to_string("")?
  );

  // Three tokens at one position.
  assert_eq!(
    "Synonym(multi2 multi3 triplemulti)",
    qp.parse("triplemulti")?.to_string("")?
  );
  assert_eq!(
    "foo Synonym(multi2 multi3 triplemulti) foobar",
    qp.parse("foo triplemulti foobar")?.to_string("")?
  );

  // Phrase with non-default slop.
  assert_eq!(
    "\"(multi multi2) foo\"~10",
    qp.parse("\"multi foo\"~10")?.to_string("")?
  );

  // Phrase with non-default boost.
  assert_eq!(
    "(\"(multi multi2) foo\")^2.0",
    qp.parse("\"multi foo\"^2")?.to_string("")?
  );

  // Phrase after changing default slop.
  qp.base_mut().set_phrase_slop(99);
  assert_eq!(
    "\"(multi multi2) foo\"~99 bar",
    qp.parse("\"multi foo\" bar")?.to_string("")?
  );
  assert_eq!(
    "\"(multi multi2) foo\"~99 \"foo bar\"~2",
    qp.parse("\"multi foo\" \"foo bar\"~2")?.to_string("")?
  );
  qp.base_mut().set_phrase_slop(0);

  // Non-default operator.
  qp.base_mut()
    .set_default_operator(QueryParserBase::AND_OPERATOR);
  assert_eq!(
    "+Synonym(multi multi2) +foo",
    qp.parse("multi foo")?.to_string("")?
  );
  Ok(())
}

#[test]
fn test_multi_analyzer_with_subclass_of_query_parser() -> Result<()> {
  let mut qp = DumbQueryParser::new("", AnalyzerEnum::Custom(Box::new(MultiAnalyzer::default())));
  qp.parser.base_mut().set_phrase_slop(99); // Modified default slop.

  // Call the base's get_field_query directly to compare phrase and multi-phrase
  // queries with modified default slop.
  assert_eq!(
    "\"foo bar\"~99",
    qp.get_super_field_query("", "foo bar", true)?
      .to_string("")?
  );
  assert_eq!(
    "\"(multi multi2) bar\"~99",
    qp.get_super_field_query("", "multi bar", true)?
      .to_string("")?
  );

  // Ask the custom parser to parse a phrase with the modified default slop.
  assert_eq!(
    "\"(multi multi2) foo\"~99 bar",
    qp.parse("\"multi foo\" bar")?.to_string("")?
  );
  Ok(())
}

#[test]
fn test_pos_increment_analyzer() -> Result<()> {
  let qp = QueryParser::new(
    "",
    AnalyzerEnum::Custom(Box::new(PosIncrementAnalyzer::default())),
  );
  assert_eq!("quick brown", qp.parse("the quick brown")?.to_string("")?);
  assert_eq!(
    "quick brown fox",
    qp.parse("the quick brown fox")?.to_string("")?
  );
  Ok(())
}

/// Expands "multi" to "multi" and "multi2", both at the same position, and
/// expands "triplemulti" to "triplemulti", "multi3", and "multi2".
#[derive(Default)]
struct MultiAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for MultiAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let result = MockTokenizer::new(random());
    let stream = AnalyzerTokenStreams::Custom(Box::new(TestFilter::new(result)));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MultiAnalyzer);

struct TestFilter<T> {
  base: TokenFilterBase<T>,
  // Each filter owns its pending tokens so parallel tests cannot share them.
  multi_token: i32,
  prev_type: String,
  prev_start_offset: i32,
  prev_end_offset: i32,
}

impl<T: TokenStream<Attrs = Attributes>> TestFilter<T> {
  fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::PositionIncrement,
        AttributeKey::Offset,
        AttributeKey::Type,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      multi_token: 0,
      prev_type: String::new(),
      prev_start_offset: 0,
      prev_end_offset: 0,
    }
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for TestFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.multi_token > 0 {
      let term = format!("multi{}", self.multi_token + 1);
      let attributes = self.base.get_attribute_source_mut();
      attributes.set_empty()?.append_str(Some(&term))?;
      attributes.set_offset(self.prev_start_offset, self.prev_end_offset)?;
      attributes.set_type(&self.prev_type)?;
      attributes.set_position_increment(0)?;
      self.multi_token -= 1;
      return Ok(true);
    }

    if !self.base.input.increment_token()? {
      return Ok(false);
    }

    let attributes = self.base.get_attribute_source();
    self.prev_type.clear();
    self.prev_type.push_str(attributes.type_()?);
    self.prev_start_offset = attributes.start_offset()?;
    self.prev_end_offset = attributes.end_offset()?;
    let term: String = attributes.buffer()?[..attributes.length()?]
      .iter()
      .collect();
    if term == "triplemulti" {
      self.multi_token = 2;
    } else if term == "multi" {
      self.multi_token = 1;
    }
    Ok(true)
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.prev_type.clear();
    self.prev_start_offset = 0;
    self.prev_end_offset = 0;
    Ok(())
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

impl<T: TokenStream<Attrs = Attributes>> Closeable for TestFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for TestFilter<T> {}

/// Analyzes "the quick brown" as quick(incr=2) brown(incr=1). It expects input
/// beginning with "the quick brown".
#[derive(Default)]
struct PosIncrementAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for PosIncrementAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let result = MockTokenizer::new(random());
    let stream = AnalyzerTokenStreams::Custom(Box::new(TestPosIncrementFilter::new(result)));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(PosIncrementAnalyzer);

struct TestPosIncrementFilter<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream<Attrs = Attributes>> TestPosIncrementFilter<T> {
  fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::PositionIncrement]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for TestPosIncrementFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    while self.base.input.increment_token()? {
      let attributes = self.base.get_attribute_source_mut();
      let term: String = attributes.buffer()?[..attributes.length()?]
        .iter()
        .collect();
      if term == "the" {
        // Stopword, do nothing.
      } else if term == "quick" {
        attributes.set_position_increment(2)?;
        return Ok(true);
      } else {
        attributes.set_position_increment(1)?;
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

impl<T: TokenStream<Attrs = Attributes>> Closeable for TestPosIncrementFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for TestPosIncrementFilter<T> {}

/// Wraps `QueryParser` to customize field query creation.
struct DumbQueryParser {
  parser: QueryParser,
}

impl DumbQueryParser {
  fn new(field: &str, analyzer: AnalyzerEnum) -> Self {
    Self {
      parser: QueryParser::new(field, analyzer),
    }
  }

  /// Exposes the base version.
  fn get_super_field_query(&self, field: &str, query_text: &str, quoted: bool) -> Result<Query> {
    self
      .parser
      .get_field_query(Some(field), query_text, quoted)?
      .ok_or_else(|| LuceneError::illegal_state("expected a field query"))
  }
}

impl ClassicQueryParser for DumbQueryParser {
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

  /// Wraps the result in an `AssertingQuery` to hide its concrete query type
  /// while preserving its string representation.
  fn get_field_query(
    &self,
    field: Option<&str>,
    query_text: &str,
    quoted: bool,
  ) -> Result<Option<Query>> {
    let field = field.ok_or_else(|| LuceneError::illegal_state("expected a query field"))?;
    let query = self.get_super_field_query(field, query_text, quoted)?;
    Ok(Some(AssertingQuery::new(&mut random(), query).into()))
  }
}
