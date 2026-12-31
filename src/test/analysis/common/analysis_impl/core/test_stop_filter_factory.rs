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
use crate::analysis::common::analysis_impl::core::stop_filter_factory::StopFilterFactory;
use crate::analysis::common::analysis_impl::en::english_analyzer::ENGLISH_STOP_WORDS_SET;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use std::path::Path;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestStopFilterFactory;

fn token_filter_factory(args: &[&str]) -> Result<StopFilterFactory<Arc<CharArraySet>>> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory");
  token_filter_factory_with_loader(StopFilterFactory::new, loader, args)
}

#[test]
fn test_inform() -> Result<()> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory");
  assert!(loader.is_dir());
  let factory = token_filter_factory(&["words", "stop-1.txt", "ignoreCase", "true"])?;
  let words = factory.get_stop_words();
  assert_eq!(2, words.size());
  assert!(factory.is_ignore_case());

  let factory = token_filter_factory(&["words", "stop-1.txt, stop-2.txt", "ignoreCase", "true"])?;
  let words = factory.get_stop_words();
  assert_eq!(4, words.size());
  assert!(factory.is_ignore_case());

  let factory = token_filter_factory(&[
    "words",
    "stop-snowball.txt",
    "format",
    "snowball",
    "ignoreCase",
    "true",
  ])?;
  let words = factory.get_stop_words();
  assert_eq!(8, words.size());
  for word in [
    "he", "him", "his", "himself", "she", "her", "hers", "herself",
  ] {
    assert!(words.contains_key_str(word));
  }

  // Defaults.
  let factory = token_filter_factory(&[])?;
  let words = factory.get_stop_words();
  assert_eq!(ENGLISH_STOP_WORDS_SET.size(), words.size());
  for word in ENGLISH_STOP_WORDS_SET.iter() {
    assert!(words.contains_key(word, 0, word.len()));
  }
  assert!(!factory.is_ignore_case());
  Ok(())
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() {
  let Err(expected) = token_filter_factory(&["bogusArg", "bogusValue"]) else {
    panic!("accepted bogus parameter")
  };
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
}

// Reject unsupported word-list formats and formats that require a missing file.
#[test]
fn test_bogus_formats() {
  let Err(expected) = token_filter_factory(&["words", "stop-snowball.txt", "format", "bogus"])
  else {
    panic!("accepted bogus format")
  };
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  let msg = expected.to_string();
  assert!(msg.contains("Unknown"), "{msg}");
  assert!(msg.contains("format"), "{msg}");
  assert!(msg.contains("bogus"), "{msg}");
  // Implicit default words file.
  let Err(expected) = token_filter_factory(&["format", "bogus"]) else {
    panic!("accepted format without words")
  };
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  let msg = expected.to_string();
  assert!(msg.contains("can not be specified"), "{msg}");
  assert!(msg.contains("format"), "{msg}");
  assert!(msg.contains("bogus"), "{msg}");
}
