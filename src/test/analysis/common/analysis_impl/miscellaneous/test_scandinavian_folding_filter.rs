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
use crate::analysis::common::analysis_impl::miscellaneous::scandinavian_folding_filter::ScandinavianFoldingFilter;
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
struct TestScandinavianFoldingFilter;

struct ScandinavianFoldingAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for ScandinavianFoldingAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let stream = ScandinavianFoldingFilter::new(tokenizer);
    let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(stream);
    Ok(TokenStreamComponents::new(stream, None))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
impl Closeable for ScandinavianFoldingAnalyzer {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
fn set_up() -> ScandinavianFoldingAnalyzer {
  ScandinavianFoldingAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  }
}
#[test]
fn test() -> Result<()> {
  let mut analyzer = set_up();
  // Each replacement can shorten the term. Exercise adjacent pairs and pairs at the end so
  // lookahead stays within the current length.
  check_one_term(&mut random(), &analyzer, "aeäaeeea", "aaaeea")?;
  check_one_term(&mut random(), &analyzer, "aeäaeeeae", "aaaeea")?;
  check_one_term(&mut random(), &analyzer, "aeaeeeae", "aaeea")?;
  check_one_term(&mut random(), &analyzer, "bøen", "boen")?;
  check_one_term(&mut random(), &analyzer, "åene", "aene")?;
  check_one_term(&mut random(), &analyzer, "blåbærsyltetøj", "blabarsyltetoj")?;
  check_one_term(
    &mut random(),
    &analyzer,
    "blaabaarsyltetoej",
    "blabarsyltetoj",
  )?;
  check_one_term(&mut random(), &analyzer, "blåbärsyltetöj", "blabarsyltetoj")?;
  check_one_term(&mut random(), &analyzer, "raksmorgas", "raksmorgas")?;
  check_one_term(&mut random(), &analyzer, "räksmörgås", "raksmorgas")?;
  check_one_term(&mut random(), &analyzer, "ræksmørgås", "raksmorgas")?;
  check_one_term(&mut random(), &analyzer, "raeksmoergaas", "raksmorgas")?;
  check_one_term(&mut random(), &analyzer, "ræksmörgaos", "raksmorgas")?;
  check_one_term(&mut random(), &analyzer, "ab", "ab")?;
  check_one_term(&mut random(), &analyzer, "ob", "ob")?;
  check_one_term(&mut random(), &analyzer, "Ab", "Ab")?;
  check_one_term(&mut random(), &analyzer, "Ob", "Ob")?;
  // For two-letter spellings, the first letter determines the case of the replacement.
  check_one_term(&mut random(), &analyzer, "å", "a")?;
  check_one_term(&mut random(), &analyzer, "aa", "a")?;
  check_one_term(&mut random(), &analyzer, "aA", "a")?;
  check_one_term(&mut random(), &analyzer, "ao", "a")?;
  check_one_term(&mut random(), &analyzer, "aO", "a")?;
  check_one_term(&mut random(), &analyzer, "AA", "A")?;
  check_one_term(&mut random(), &analyzer, "Aa", "A")?;
  check_one_term(&mut random(), &analyzer, "Ao", "A")?;
  check_one_term(&mut random(), &analyzer, "AO", "A")?;
  check_one_term(&mut random(), &analyzer, "æ", "a")?;
  check_one_term(&mut random(), &analyzer, "ä", "a")?;
  check_one_term(&mut random(), &analyzer, "Æ", "A")?;
  check_one_term(&mut random(), &analyzer, "Ä", "A")?;
  check_one_term(&mut random(), &analyzer, "ae", "a")?;
  check_one_term(&mut random(), &analyzer, "aE", "a")?;
  check_one_term(&mut random(), &analyzer, "Ae", "A")?;
  check_one_term(&mut random(), &analyzer, "AE", "A")?;
  check_one_term(&mut random(), &analyzer, "ö", "o")?;
  check_one_term(&mut random(), &analyzer, "ø", "o")?;
  check_one_term(&mut random(), &analyzer, "Ö", "O")?;
  check_one_term(&mut random(), &analyzer, "Ø", "O")?;
  check_one_term(&mut random(), &analyzer, "oo", "o")?;
  check_one_term(&mut random(), &analyzer, "oe", "o")?;
  check_one_term(&mut random(), &analyzer, "oO", "o")?;
  check_one_term(&mut random(), &analyzer, "oE", "o")?;
  check_one_term(&mut random(), &analyzer, "Oo", "O")?;
  check_one_term(&mut random(), &analyzer, "Oe", "O")?;
  check_one_term(&mut random(), &analyzer, "OO", "O")?;
  check_one_term(&mut random(), &analyzer, "OE", "O")?;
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
      let filter = ScandinavianFoldingFilter::new(tokenizer);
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
  let analyzer = Arc::new(set_up());
  check_random_data(&mut random(), &analyzer, 200 * random_multiplier(), 20)?;
  Arc::into_inner(analyzer)
    .expect("released analyzer")
    .close()
}
