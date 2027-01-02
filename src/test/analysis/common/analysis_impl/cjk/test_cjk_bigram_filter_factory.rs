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
use crate::analysis::common::analysis_impl::cjk::cjk_bigram_filter_factory::CJKBigramFilterFactory;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;

use crate::core::analysis::reader::StringReader;
use crate::core::analysis::standard::standard_tokenizer_factory::StandardTokenizerFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::{
  token_filter_factory, tokenizer_factory,
};

#[allow(dead_code)] // for quick search
struct TestCJKBigramFilterFactory;

#[test]
fn test_defaults() -> Result<()> {
  let reader = StringReader::new("多くの学生が試験に落ちた。");
  let mut stream = tokenizer_factory(StandardTokenizerFactory::new, &[])?.create()?;
  stream.set_reader(reader.into())?;
  let mut stream = token_filter_factory(CJKBigramFilterFactory::new, &[])?.create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[
      "多く", "くの", "の学", "学生", "生が", "が試", "試験", "験に", "に落", "落ち", "ちた",
    ],
  )
}

#[test]
fn test_han_only() -> Result<()> {
  let reader = StringReader::new("多くの学生が試験に落ちた。");
  let mut stream = tokenizer_factory(StandardTokenizerFactory::new, &[])?.create()?;
  stream.set_reader(reader.into())?;
  let mut stream =
    token_filter_factory(CJKBigramFilterFactory::new, &["hiragana", "false"])?.create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[
      "多", "く", "の", "学生", "が", "試験", "に", "落", "ち", "た",
    ],
  )
}

#[test]
fn test_han_only_unigrams() -> Result<()> {
  let reader = StringReader::new("多くの学生が試験に落ちた。");
  let mut stream = tokenizer_factory(StandardTokenizerFactory::new, &[])?.create()?;
  stream.set_reader(reader.into())?;
  let mut stream = token_filter_factory(
    CJKBigramFilterFactory::new,
    &["hiragana", "false", "outputUnigrams", "true"],
  )?
  .create(stream);
  assert_token_stream_contents12(
    &mut stream,
    &[
      "多", "く", "の", "学", "学生", "生", "が", "試", "試験", "験", "に", "落", "ち", "た",
    ],
  )
}

#[test]
fn test_bogus_arguments() {
  let expected = token_filter_factory(CJKBigramFilterFactory::new, &["bogusArg", "bogusValue"])
    .expect_err("bogus argument");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
}
