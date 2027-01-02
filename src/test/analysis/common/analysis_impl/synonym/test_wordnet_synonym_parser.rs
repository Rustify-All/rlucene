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
use super::synonym_analyzer;

use crate::analysis::common::analysis_impl::synonym::{
  synonym_map::Parser, wordnet_synonym_parser::WordnetSynonymParser,
};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, assert_analyzes_to7, assert_analyzes_to10,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer::WHITESPACE;
use crate::test_framework::core::util::lucene_test_case::random;
#[allow(dead_code)] // for quick search
struct TestWordnetSynonymParser;
#[test]
fn test_synonyms() -> Result<()> {
  let test_file = concat!(
    "s(100000001,1,'woods',n,1,0).\n",
    "s(100000001,2,'wood',n,1,0).\n",
    "s(100000001,3,'forest',n,1,0).\n",
    "s(100000002,1,'wolfish',n,1,0).\n",
    "s(100000002,2,'ravenous',n,1,0).\n",
    "s(100000003,1,'king',n,1,1).\n",
    "s(100000003,2,'baron',n,1,1).\n",
    "s(100000004,1,'king''s evil',n,1,1).\n",
    "s(100000004,2,'king''s meany',n,1,1).\n",
  );
  let mut analyzer = MockAnalyzer::new(&mut random());
  let mut parser = WordnetSynonymParser::new(true, true, &analyzer)?;
  parser.parse(test_file.as_bytes())?;
  let map = parser.build()?;
  analyzer.close()?;
  let mut analyzer = synonym_analyzer(map, WHITESPACE.clone(), false, false);
  assert_analyzes_to10(
    &mut random(),
    &analyzer,
    "Lost in the woods",
    &["Lost", "in", "the", "woods", "wood", "forest"],
    Some(&[0, 5, 8, 12, 12, 12]),
    Some(&[4, 7, 11, 17, 17, 17]),
    Some(&[1, 1, 1, 1, 0, 0]),
  )?;
  assert_analyzes_to6(&mut random(), &analyzer, "king", &["king", "baron"])?;
  assert_analyzes_to6(
    &mut random(),
    &analyzer,
    "king's evil",
    &["king's", "king's", "evil", "meany"],
  )?;
  assert_analyzes_to7(
    &mut random(),
    &analyzer,
    "Lost in the forest",
    &["Lost", "in", "the", "forest", "woods", "wood"],
    Some(&["word", "word", "word", "word", "SYNONYM", "SYNONYM"]),
  )?;
  analyzer.close()
}
