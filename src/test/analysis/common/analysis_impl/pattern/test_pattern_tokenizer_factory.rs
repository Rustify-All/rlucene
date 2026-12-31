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
use crate::analysis::common::analysis_impl::pattern::pattern_tokenizer_factory::PatternTokenizerFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::tokenizer_factory;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, new_attribute_factory,
};
#[allow(dead_code)] // for quick search
struct TestPatternTokenizerFactory;

// Create a split tokenizer with the supplied attributes and the default group.
#[test]
fn test_factory() -> Result<()> {
  let mut stream = tokenizer_factory(PatternTokenizerFactory::new, &["pattern", r"[,;/\s]+"])?
    .create_with_att(new_attribute_factory()?)?;
  stream.set_reader("Günther Günther is here".into())?;
  assert_token_stream_contents12(&mut stream, &["Günther", "Günther", "is", "here"])
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() -> Result<()> {
  let err = tokenizer_factory(
    PatternTokenizerFactory::new,
    &["pattern", "something", "bogusArg", "bogusValue"],
  )
  .expect_err("bogus argument");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(err.to_string().contains("Unknown parameters"));
  Ok(())
}
