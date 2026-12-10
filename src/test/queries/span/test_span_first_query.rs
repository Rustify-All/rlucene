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

use super::span_test_util::{span_first_query, span_not_query, span_term_query};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::index_reader::IndexReader;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::automation::reg_exp::RegExp;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer::SIMPLE;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_searcher, new_text_field, random,
};
use std::collections::HashMap;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestSpanFirstQuery;

#[test]
fn test_start_positions() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;

  // Mimic StopAnalyzer.
  let stop_set = CharacterRunAutomaton::new(RegExp::from_string("the|a|of")?.to_automaton()?)?;
  let analyzer = MockAnalyzer::with_filter(&mut random, SIMPLE.clone(), true, stop_set);

  let writer = RandomIndexWriter::with_analyzer(&mut random, dir.clone(), analyzer)?;
  let mut field_to_type = HashMap::new();
  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    "field",
    "the quick brown fox",
    Store::No,
    &mut field_to_type,
  )?);
  writer.add_document(&mut random, doc)?;
  let mut doc2 = Document::new();
  doc2.add(new_text_field(
    &mut random,
    "field",
    "quick brown fox",
    Store::No,
    &mut field_to_type,
  )?);
  writer.add_document(&mut random, doc2)?;

  let reader = Arc::new(writer.get_reader(&mut random)?);
  let searcher = new_searcher(&mut random, reader.clone())?;

  // User queries on "starts-with quick".
  let mut sfq = span_first_query(span_term_query("field", "quick"), 1);
  assert_eq!(1, searcher.search(sfq.clone(), 10)?.total_hits.value());

  // User queries on "starts-with the quick".
  let include = span_first_query(span_term_query("field", "quick"), 2);
  sfq = span_not_query(include, sfq)?;
  assert_eq!(1, searcher.search(sfq, 10)?.total_hits.value());

  writer.close(&mut random)?;
  reader.close()?;
  dir.close()
}
