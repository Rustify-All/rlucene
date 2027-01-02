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
mod base_synonym_parser_test_case;
mod test_multi_word_synonyms;
mod test_solr_synonym_parser;
mod test_synonym_filter_factory;
mod test_synonym_graph_filter;
mod test_synonym_map_filter;
mod test_wordnet_synonym_parser;
mod word2vec;
use crate::analysis::common::analysis_impl::synonym::{
  synonym_filter::SynonymFilter, synonym_map::SynonymMap,
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_tokenizer::MockTokenizer;
use crate::test_framework::core::util::lucene_test_case::random;
use std::sync::Arc;

struct SynonymTestAnalyzer<F> {
  stored: AnalyzerStoredValue,
  components: F,
}
impl<F> SynonymTestAnalyzer<F> {
  fn new(components: F) -> Self {
    Self {
      stored: AnalyzerStoredValue::new(),
      components,
    }
  }
}
impl<F: Fn() -> Result<TokenStreamComponents> + Send + Sync> Analyzer for SynonymTestAnalyzer<F> {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    (self.components)()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored
  }
}
impl<F> Closeable for SynonymTestAnalyzer<F> {
  fn close(&mut self) -> Result<()> {
    self.stored.close()
  }
}

fn synonym_analyzer(
  map: SynonymMap,
  tokenizer_mode: CharacterRunAutomaton,
  lower_case: bool,
  ignore_case: bool,
) -> SynonymTestAnalyzer<impl Fn() -> Result<TokenStreamComponents>> {
  let map = Arc::new(map);
  SynonymTestAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), tokenizer_mode.clone(), lower_case);
    let filter = SynonymFilter::new(tokenizer, Arc::clone(&map), ignore_case)?;
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filter)),
      None,
    ))
  })
}
