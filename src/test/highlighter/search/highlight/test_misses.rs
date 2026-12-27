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
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::search::term_query::TermQuery;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::highlighter::search::highlight::highlighter::Highlighter;
use crate::highlighter::search::highlight::query_scorer::QueryScorer;
use crate::highlighter::search::highlight::simple_html_formatter::SimpleHTMLFormatter;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer::WHITESPACE;
use crate::test_framework::core::util::lucene_test_case::random;
use std::panic::{AssertUnwindSafe, catch_unwind};
#[allow(dead_code)] // for quick search
struct TestMisses;

#[test]
fn test_term_query() -> Result<()> {
  let mut analyzer = MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false);
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query = TermQuery::new(Term::from_text("test", "foo"));
    let mut highlighter =
      Highlighter::with_formatter(SimpleHTMLFormatter::new(), QueryScorer::new(query));
    assert_eq!(
      Some("this is a <B>foo</B> bar example"),
      highlighter
        .get_best_fragment_with_analyzer(&analyzer, "test", "this is a foo bar example")?
        .as_deref()
    );
    assert_eq!(
      None,
      highlighter.get_best_fragment_with_analyzer(&analyzer, "test", "this does not match")?
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| analyzer.close()));
  IOUtils::use_or_suppress_caught_result(result, close_result)
}

#[test]
fn test_boolean_query() -> Result<()> {
  let mut analyzer = MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false);
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut query = Builder::new();
    query.add(TermQuery::new(Term::from_text("test", "foo")), Occur::Must)?;
    query.add(TermQuery::new(Term::from_text("test", "bar")), Occur::Must)?;
    let mut highlighter =
      Highlighter::with_formatter(SimpleHTMLFormatter::new(), QueryScorer::new(query.build()));
    assert_eq!(
      Some("this is a <B>foo</B> <B>bar</B> example"),
      highlighter
        .get_best_fragment_with_analyzer(&analyzer, "test", "this is a foo bar example")?
        .as_deref()
    );
    assert_eq!(
      None,
      highlighter.get_best_fragment_with_analyzer(&analyzer, "test", "this does not match")?
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| analyzer.close()));
  IOUtils::use_or_suppress_caught_result(result, close_result)
}

#[test]
fn test_phrase_query() -> Result<()> {
  let mut analyzer = MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false);
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query = PhraseQuery::from_terms_no_slop("test", ["foo", "bar"])?;
    let mut highlighter =
      Highlighter::with_formatter(SimpleHTMLFormatter::new(), QueryScorer::new(query));
    assert_eq!(
      Some("this is a <B>foo</B> <B>bar</B> example"),
      highlighter
        .get_best_fragment_with_analyzer(&analyzer, "test", "this is a foo bar example")?
        .as_deref()
    );
    assert_eq!(
      None,
      highlighter.get_best_fragment_with_analyzer(&analyzer, "test", "this does not match")?
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| analyzer.close()));
  IOUtils::use_or_suppress_caught_result(result, close_result)
}

#[test]
fn test_span_near_query() -> Result<()> {
  let mut analyzer = MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false);
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text("test", "foo")).into(),
        SpanTermQuery::new(Term::from_text("test", "bar")).into(),
      ],
      0,
      true,
    )?;
    let mut highlighter =
      Highlighter::with_formatter(SimpleHTMLFormatter::new(), QueryScorer::new(query));
    assert_eq!(
      Some("this is a <B>foo</B> <B>bar</B> example"),
      highlighter
        .get_best_fragment_with_analyzer(&analyzer, "test", "this is a foo bar example")?
        .as_deref()
    );
    assert_eq!(
      None,
      highlighter.get_best_fragment_with_analyzer(&analyzer, "test", "this does not match")?
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| analyzer.close()));
  IOUtils::use_or_suppress_caught_result(result, close_result)
}
