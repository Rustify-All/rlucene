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
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_synonym_filter::MockSynonymFilter;
use crate::test_framework::core::analysis::mock_tokenizer::MockTokenizer;
use parking_lot::Mutex;
use rand::rngs::StdRng;
use rand::{Rng, RngExt, SeedableRng};

/// Adds the synonym `dog` for `dogs` and `cavy` for `guinea pig`.
pub struct MockSynonymAnalyzer {
  random: Mutex<StdRng>,
  stored_value: AnalyzerStoredValue,
}

impl MockSynonymAnalyzer {
  pub fn new<R: Rng + ?Sized>(random: &mut R) -> Self {
    Self {
      random: Mutex::new(StdRng::seed_from_u64(random.random())),
      stored_value: AnalyzerStoredValue::new(),
    }
  }

  pub(crate) fn synonym_stream(&self) -> MockSynonymFilter<MockTokenizer<StdRng>> {
    let random = StdRng::seed_from_u64(self.random.lock().random());
    let tokenizer = MockTokenizer::new(random);
    MockSynonymFilter::new(tokenizer)
  }
}

impl Analyzer for MockSynonymAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let stream = AnalyzerTokenStreams::Custom(Box::new(self.synonym_stream()));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MockSynonymAnalyzer);
