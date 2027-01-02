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
use crate::analysis::common::analysis_impl::miscellaneous::keep_word_filter_factory::KeepWordFilterFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use std::path::Path;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestKeepFilterFactory;

fn token_filter_factory(args: &[&str]) -> Result<KeepWordFilterFactory<Option<Arc<CharArraySet>>>> {
  token_filter_factory_with_loader(
    KeepWordFilterFactory::new,
    Path::new(file!())
      .parent()
      .expect("test resource directory"),
    args,
  )
}

#[test]
fn test_inform() -> Result<()> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory");
  assert!(loader.is_dir());
  let factory = token_filter_factory(&["words", "keep-1.txt", "ignoreCase", "true"])?;
  assert_eq!(2, factory.get_words().expect("word list").size());
  // A comma-separated resource list contributes words from both files.
  let factory = token_filter_factory(&["words", "keep-1.txt, keep-2.txt", "ignoreCase", "true"])?;
  assert_eq!(4, factory.get_words().expect("both lists").size());
  // The Snowball reader can load multiple words per line. Verify each entry in the resulting set.
  let factory = token_filter_factory(&[
    "words",
    "keep-snowball.txt",
    "format",
    "snowball",
    "ignoreCase",
    "true",
  ])?;
  let words = factory.get_words().expect("snowball word list");
  assert_eq!(8, words.size());
  for word in [
    "he", "him", "his", "himself", "she", "her", "hers", "herself",
  ] {
    assert!(words.contains_key_str(word));
  }
  // Without a words resource the set is absent and matching defaults to case-sensitive.
  let factory = token_filter_factory(&[])?;
  assert!(factory.get_words().is_none());
  assert!(!factory.is_ignore_case());
  Ok(())
}

#[test]
fn test_bogus_arguments() -> Result<()> {
  let error = token_filter_factory(&["bogusArg", "bogusValue"])
    .err()
    .expect("invalid arguments");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(error.to_string().contains("Unknown parameters"), "{error}");
  Ok(())
}
