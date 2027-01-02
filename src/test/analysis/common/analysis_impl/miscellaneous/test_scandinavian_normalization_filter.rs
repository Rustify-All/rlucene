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
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::analysis::common::analysis_impl::miscellaneous::scandinavian_normalization_filter::ScandinavianNormalizationFilter;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_one_term, check_random_data,
};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::lucene_test_case::random_multiplier;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestScandinavianNormalizationFilter;

struct ScandinavianNormalizationAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for ScandinavianNormalizationAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let stream = ScandinavianNormalizationFilter::new(tokenizer);
    let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(stream);
    Ok(TokenStreamComponents::new(stream, None))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
impl Closeable for ScandinavianNormalizationAnalyzer {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
fn create_analyzer() -> ScandinavianNormalizationAnalyzer {
  ScandinavianNormalizationAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  }
}
#[test]
fn test_default() -> Result<()> {
  let mut analyzer = create_analyzer();
  // Each replacement can shorten the term. Exercise adjacent pairs and pairs at the end so
  // lookahead stays within the current length.
  check_one_term(&mut random(), &analyzer, "aeäaeeea", "æææeea")?;
  check_one_term(&mut random(), &analyzer, "aeäaeeeae", "æææeeæ")?;
  check_one_term(&mut random(), &analyzer, "aeaeeeae", "ææeeæ")?;
  check_one_term(&mut random(), &analyzer, "bøen", "bøen")?;
  check_one_term(&mut random(), &analyzer, "bOEen", "bØen")?;
  check_one_term(&mut random(), &analyzer, "åene", "åene")?;
  check_one_term(&mut random(), &analyzer, "blåbærsyltetøj", "blåbærsyltetøj")?;
  check_one_term(
    &mut random(),
    &analyzer,
    "blaabaersyltetöj",
    "blåbærsyltetøj",
  )?;
  check_one_term(&mut random(), &analyzer, "räksmörgås", "ræksmørgås")?;
  check_one_term(&mut random(), &analyzer, "raeksmörgaos", "ræksmørgås")?;
  check_one_term(&mut random(), &analyzer, "raeksmörgaas", "ræksmørgås")?;
  check_one_term(&mut random(), &analyzer, "raeksmoergås", "ræksmørgås")?;
  check_one_term(&mut random(), &analyzer, "ab", "ab")?;
  check_one_term(&mut random(), &analyzer, "ob", "ob")?;
  check_one_term(&mut random(), &analyzer, "Ab", "Ab")?;
  check_one_term(&mut random(), &analyzer, "Ob", "Ob")?;
  // For two-letter spellings, the first letter determines the case of the replacement.
  check_one_term(&mut random(), &analyzer, "å", "å")?;
  check_one_term(&mut random(), &analyzer, "aa", "å")?;
  check_one_term(&mut random(), &analyzer, "aA", "å")?;
  check_one_term(&mut random(), &analyzer, "ao", "å")?;
  check_one_term(&mut random(), &analyzer, "aO", "å")?;
  check_one_term(&mut random(), &analyzer, "AA", "Å")?;
  check_one_term(&mut random(), &analyzer, "Aa", "Å")?;
  check_one_term(&mut random(), &analyzer, "Ao", "Å")?;
  check_one_term(&mut random(), &analyzer, "AO", "Å")?;
  check_one_term(&mut random(), &analyzer, "æ", "æ")?;
  check_one_term(&mut random(), &analyzer, "ä", "æ")?;
  check_one_term(&mut random(), &analyzer, "Æ", "Æ")?;
  check_one_term(&mut random(), &analyzer, "Ä", "Æ")?;
  check_one_term(&mut random(), &analyzer, "ae", "æ")?;
  check_one_term(&mut random(), &analyzer, "aE", "æ")?;
  check_one_term(&mut random(), &analyzer, "Ae", "Æ")?;
  check_one_term(&mut random(), &analyzer, "AE", "Æ")?;
  check_one_term(&mut random(), &analyzer, "ö", "ø")?;
  check_one_term(&mut random(), &analyzer, "ø", "ø")?;
  check_one_term(&mut random(), &analyzer, "Ö", "Ø")?;
  check_one_term(&mut random(), &analyzer, "Ø", "Ø")?;
  check_one_term(&mut random(), &analyzer, "oo", "ø")?;
  check_one_term(&mut random(), &analyzer, "oe", "ø")?;
  check_one_term(&mut random(), &analyzer, "oO", "ø")?;
  check_one_term(&mut random(), &analyzer, "oE", "ø")?;
  check_one_term(&mut random(), &analyzer, "Oo", "Ø")?;
  check_one_term(&mut random(), &analyzer, "Oe", "Ø")?;
  check_one_term(&mut random(), &analyzer, "OO", "Ø")?;
  check_one_term(&mut random(), &analyzer, "OE", "Ø")?;
  analyzer.close()
}
// The keyword tokenizer supplies an empty term. Looking for a second character must be safe.
#[test]
fn test_empty_term() -> Result<()> {
  struct EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue,
  }

  impl Analyzer for EmptyTermAnalyzer {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let tokenizer = KeywordTokenizer::new()?;
      let filter = ScandinavianNormalizationFilter::new(tokenizer);
      let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(filter);
      Ok(TokenStreamComponents::new(stream, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored_value
    }
  }

  impl Closeable for EmptyTermAnalyzer {
    fn close(&mut self) -> Result<()> {
      self.stored_value.close()
    }
  }
  let mut a = EmptyTermAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  };
  check_one_term(&mut random(), &a, "", "")?;
  a.close()
}
// Check the token stream after processing random Unicode input.
#[test]
fn test_random_data() -> Result<()> {
  let analyzer = Arc::new(create_analyzer());
  check_random_data(&mut random(), &analyzer, 200 * random_multiplier(), 20)?;
  Arc::into_inner(analyzer)
    .expect("released analyzer")
    .close()
}
