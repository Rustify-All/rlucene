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
use crate::analysis::common::analysis_impl::miscellaneous::scandinavian_normalizer::{
  Foldings, ScandinavianNormalizer,
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::check_one_term;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStreamAttributes;
use crate::core::util::attribute_source::AttributeSource;

#[allow(dead_code)] // for quick search
struct TestScandinavianNormalizer;

// With all optional conversions disabled, all five two-letter spellings remain intact.
#[test]
fn test_no_foldings() -> Result<()> {
  let mut analyzer = create_analyzer([]);
  check_one_term(&mut random(), &analyzer, "aa", "aa")?;
  check_one_term(&mut random(), &analyzer, "ao", "ao")?;
  check_one_term(&mut random(), &analyzer, "ae", "ae")?;
  check_one_term(&mut random(), &analyzer, "oo", "oo")?;
  check_one_term(&mut random(), &analyzer, "oe", "oe")?;
  analyzer.close()
}

// Enable one pair at a time. Check all four case combinations and leave unrelated pairs alone.
#[test]
fn test_ae_folding() -> Result<()> {
  let mut analyzer = create_analyzer([Foldings::AE]);
  check_one_term(&mut random(), &analyzer, "aa", "aa")?;
  check_one_term(&mut random(), &analyzer, "ao", "ao")?;
  check_one_term(&mut random(), &analyzer, "ae", "æ")?;
  check_one_term(&mut random(), &analyzer, "aE", "æ")?;
  check_one_term(&mut random(), &analyzer, "Ae", "Æ")?;
  check_one_term(&mut random(), &analyzer, "AE", "Æ")?;
  check_one_term(&mut random(), &analyzer, "oo", "oo")?;
  check_one_term(&mut random(), &analyzer, "oe", "oe")?;
  analyzer.close()
}

#[test]
fn test_aa_folding() -> Result<()> {
  let mut analyzer = create_analyzer([Foldings::AA]);
  check_one_term(&mut random(), &analyzer, "aa", "å")?;
  check_one_term(&mut random(), &analyzer, "aA", "å")?;
  check_one_term(&mut random(), &analyzer, "Aa", "Å")?;
  check_one_term(&mut random(), &analyzer, "AA", "Å")?;
  check_one_term(&mut random(), &analyzer, "ao", "ao")?;
  check_one_term(&mut random(), &analyzer, "ae", "ae")?;
  check_one_term(&mut random(), &analyzer, "oo", "oo")?;
  check_one_term(&mut random(), &analyzer, "oe", "oe")?;
  analyzer.close()
}

#[test]
fn test_oe_folding() -> Result<()> {
  let mut analyzer = create_analyzer([Foldings::OE]);
  check_one_term(&mut random(), &analyzer, "aa", "aa")?;
  check_one_term(&mut random(), &analyzer, "ao", "ao")?;
  check_one_term(&mut random(), &analyzer, "ae", "ae")?;
  check_one_term(&mut random(), &analyzer, "oo", "oo")?;
  check_one_term(&mut random(), &analyzer, "oe", "ø")?;
  check_one_term(&mut random(), &analyzer, "oE", "ø")?;
  check_one_term(&mut random(), &analyzer, "Oe", "Ø")?;
  check_one_term(&mut random(), &analyzer, "OE", "Ø")?;
  analyzer.close()
}

#[test]
fn test_oo_folding() -> Result<()> {
  let mut analyzer = create_analyzer([Foldings::OO]);
  check_one_term(&mut random(), &analyzer, "aa", "aa")?;
  check_one_term(&mut random(), &analyzer, "ao", "ao")?;
  check_one_term(&mut random(), &analyzer, "ae", "ae")?;
  check_one_term(&mut random(), &analyzer, "oo", "ø")?;
  check_one_term(&mut random(), &analyzer, "oO", "ø")?;
  check_one_term(&mut random(), &analyzer, "Oo", "Ø")?;
  check_one_term(&mut random(), &analyzer, "OO", "Ø")?;
  check_one_term(&mut random(), &analyzer, "oe", "oe")?;
  analyzer.close()
}

#[test]
fn test_ao_folding() -> Result<()> {
  let mut analyzer = create_analyzer([Foldings::AO]);
  check_one_term(&mut random(), &analyzer, "aa", "aa")?;
  check_one_term(&mut random(), &analyzer, "ao", "å")?;
  check_one_term(&mut random(), &analyzer, "aO", "å")?;
  check_one_term(&mut random(), &analyzer, "Ao", "Å")?;
  check_one_term(&mut random(), &analyzer, "AO", "Å")?;
  check_one_term(&mut random(), &analyzer, "ae", "ae")?;
  check_one_term(&mut random(), &analyzer, "oo", "oo")?;
  check_one_term(&mut random(), &analyzer, "oe", "oe")?;
  analyzer.close()
}

struct ScandinavianNormalizerAnalyzer {
  stored_value: AnalyzerStoredValue,
  normalizer: ScandinavianNormalizer,
}
impl Analyzer for ScandinavianNormalizerAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let stream = Normalize {
      base: TokenFilterBase::new(tokenizer),
      normalizer: self.normalizer,
    };
    let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(stream);
    Ok(TokenStreamComponents::new(stream, None))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
impl Closeable for ScandinavianNormalizerAnalyzer {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
fn create_analyzer<const N: usize>(foldings: [Foldings; N]) -> ScandinavianNormalizerAnalyzer {
  ScandinavianNormalizerAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
    normalizer: ScandinavianNormalizer::new(foldings),
  }
}

struct Normalize<T> {
  base: TokenFilterBase<T>,
  normalizer: ScandinavianNormalizer,
}
impl<T: TokenStream> TokenStream for Normalize<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (length, buffer) = att.char_term_buffer_mut()?;
    let length = self.normalizer.process_token(buffer, length);
    att.set_length(length)?;
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for Normalize<T> {}
impl<T: TokenStream> Closeable for Normalize<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
