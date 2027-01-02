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
use super::base_synonym_parser_test_case::{
  assert_analyzes_to_positions, assert_entry_absent, assert_entry_equals,
  assert_entry_equals_single,
};
use super::synonym_analyzer;
use crate::analysis::common::analysis_impl::en::english_analyzer::EnglishAnalyzer;
use crate::analysis::common::analysis_impl::synonym::{
  solr_synonym_parser::SolrSynonymParser, synonym_map::Parser,
};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to7, assert_analyzes_to8,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, SIMPLE, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
#[allow(dead_code)] // for quick search
struct TestSolrSynonymParser;
#[test]
fn test_simple() -> Result<()> {
  let test_file = concat!(
    "i-pod, ipod, ipoooood\n",
    "foo => foo bar\n",
    "foo => baz\n",
    "this test, that testing",
  );
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  parser.parse(test_file.as_bytes())?;
  let map = parser.build()?;
  analyzer.close()?;
  let mut analyzer = synonym_analyzer(map, WHITESPACE.clone(), true, true);
  assert_analyzes_to8(&mut random(), &analyzer, "ball", &["ball"], Some(&[1]))?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "i-pod",
    &["i-pod", "ipod", "ipoooood"],
    Some(&[1, 0, 0]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "foo",
    &["foo", "baz", "bar"],
    Some(&[1, 0, 1]),
  )?;
  assert_analyzes_to8(
    &mut random(),
    &analyzer,
    "this test",
    &["this", "that", "test", "testing"],
    Some(&[1, 0, 1, 0]),
  )?;
  analyzer.close()
}

#[test]
fn test_invalid_double_map() -> Result<()> {
  let test_file = "a => b => c";
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  let err = parser
    .parse(test_file.as_bytes())
    .expect_err("invalid synonym");
  assert!(matches!(err.kind(), LuceneErrorKind::Parse { .. }));
  analyzer.close()
}

#[test]
fn test_invalid_analyzes_to_nothing_output() -> Result<()> {
  let test_file = "a => 1";
  let mut analyzer = MockAnalyzer::with_automaton(&mut random(), SIMPLE.clone(), false);
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  let err = parser
    .parse(test_file.as_bytes())
    .expect_err("invalid synonym");
  assert!(matches!(err.kind(), LuceneErrorKind::Parse { .. }));
  analyzer.close()
}

#[test]
fn test_invalid_analyzes_to_nothing_input() -> Result<()> {
  let test_file = "1 => a";
  let mut analyzer = MockAnalyzer::with_automaton(&mut random(), SIMPLE.clone(), false);
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  let err = parser
    .parse(test_file.as_bytes())
    .expect_err("invalid synonym");
  assert!(matches!(err.kind(), LuceneErrorKind::Parse { .. }));
  analyzer.close()
}

#[test]
fn test_invalid_positions_input() -> Result<()> {
  let test_file = "testola => the test";
  let mut analyzer = EnglishAnalyzer::new();
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  let err = parser
    .parse(test_file.as_bytes())
    .expect_err("invalid synonym");
  assert!(matches!(err.kind(), LuceneErrorKind::Parse { .. }));
  analyzer.close()
}

#[test]
fn test_invalid_positions_output() -> Result<()> {
  let test_file = "the test => testola";
  let mut analyzer = EnglishAnalyzer::new();
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  let err = parser
    .parse(test_file.as_bytes())
    .expect_err("invalid synonym");
  assert!(matches!(err.kind(), LuceneErrorKind::Parse { .. }));
  analyzer.close()
}

#[test]
fn test_escaped_stuff() -> Result<()> {
  let test_file = concat!("a\\=>a => b\\=>b\n", "a\\,a => b\\,b",);
  let mut analyzer = MockAnalyzer::with_automaton(&mut random(), KEYWORD.clone(), false);
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  parser.parse(test_file.as_bytes())?;
  let map = parser.build()?;
  analyzer.close()?;
  let mut analyzer = synonym_analyzer(map, KEYWORD.clone(), false, false);
  assert_analyzes_to8(&mut random(), &analyzer, "ball", &["ball"], Some(&[1]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a=>a", &["b=>b"], Some(&[1]))?;
  assert_analyzes_to8(&mut random(), &analyzer, "a,a", &["b,b"], Some(&[1]))?;
  analyzer.close()
}

#[test]
fn test_position_length_and_type_simple() -> Result<()> {
  let test_file = "spider man, spiderman";
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  parser.parse(test_file.as_bytes())?;
  let map = parser.build()?;
  analyzer.close()?;
  let analyzer = synonym_analyzer(map, WHITESPACE.clone(), true, true);
  assert_analyzes_to_positions(
    &analyzer,
    "spider man",
    &["spider", "spiderman", "man"],
    &["word", "SYNONYM", "word"],
    &[1, 0, 1],
    &[1, 2, 1],
  )?;
  Ok(())
}

#[test]
fn test_types() -> Result<()> {
  let test_file = "woods, wood, forest";
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  parser.parse(test_file.as_bytes())?;
  let map = parser.build()?;
  analyzer.close()?;
  let analyzer = synonym_analyzer(map, WHITESPACE.clone(), true, true);
  assert_analyzes_to7(
    &mut random(),
    &analyzer,
    "lost in the forest",
    &["lost", "in", "the", "forest", "woods", "wood"],
    Some(&["word", "word", "word", "word", "SYNONYM", "SYNONYM"]),
  )?;
  Ok(())
}

#[test]
fn test_parse_simple() -> Result<()> {
  let test_file = concat!(
    "spider man, spiderman\n",
    "usa,united states,u s a,united states of america\n",
    "mystyped, mistyped => mistyped\n",
    "foo => foo bar\n",
    "foo => baz",
  );
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = SolrSynonymParser::new(true, true, &analyzer)?;
  parser.parse(test_file.as_bytes())?;
  let map = parser.build()?;
  analyzer.close()?;
  assert_entry_equals_single(&map, "spiderman", true, "spider man")?;
  assert_entry_equals_single(&map, "spider man", true, "spiderman")?;
  assert_entry_equals(
    &map,
    "usa",
    true,
    &["united states", "u s a", "united states of america"],
  )?;
  assert_entry_equals(
    &map,
    "united states",
    true,
    &["usa", "u s a", "united states of america"],
  )?;
  assert_entry_equals(
    &map,
    "u s a",
    true,
    &["usa", "united states", "united states of america"],
  )?;
  assert_entry_equals(
    &map,
    "united states of america",
    true,
    &["usa", "u s a", "united states"],
  )?;
  assert_entry_equals_single(&map, "mistyped", false, "mistyped")?;
  assert_entry_equals_single(&map, "mystyped", false, "mistyped")?;
  assert_entry_equals(&map, "foo", false, &["foo bar", "baz"])?;
  assert_entry_absent(&map, "baz")?;
  assert_entry_absent(&map, "bar")?;
  Ok(())
}
