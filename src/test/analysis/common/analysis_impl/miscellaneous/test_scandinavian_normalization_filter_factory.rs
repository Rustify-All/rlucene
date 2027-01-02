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
use crate::analysis::common::analysis_impl::miscellaneous::scandinavian_normalization_filter_factory::ScandinavianNormalizationFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer,WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::{assert_token_stream_contents12};
use crate::core::util::error::lucene_error::{LuceneErrorKind,Result};

#[allow(dead_code)] // for quick search
struct TestScandinavianNormalizationFilterFactory;

// The default normalizer maps Swedish variants and two-letter spellings to Scandinavian letters,
// preserving the case of the first letter.
#[test]
fn test_default() -> Result<()> {
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader("räksmörgås_ae_oe_aa_oo_ao_AE_OE_AA_OO_AO".into())?;
  let mut stream =
    token_filter_factory(ScandinavianNormalizationFilterFactory::new, &[])?.create(tokenizer);
  assert_token_stream_contents12(&mut stream, &["ræksmørgås_æ_ø_å_ø_å_Æ_Ø_Å_Ø_Å"])
}
#[test]
fn test_bogus_arguments() -> Result<()> {
  let error = token_filter_factory(
    ScandinavianNormalizationFilterFactory::new,
    &["bogusArg", "bogusValue"],
  )
  .expect_err("invalid arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(error.to_string().contains("Unknown parameters"), "{error}");
  Ok(())
}
