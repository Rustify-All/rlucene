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
use crate::analysis::common::analysis_impl::core::type_token_filter_factory::TypeTokenFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestTypeTokenFilterFactory;

fn token_filter_factory(args: &[&str]) -> Result<TypeTokenFilterFactory<Arc<HashSet<String>>>> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory");
  token_filter_factory_with_loader(TypeTokenFilterFactory::new, loader, args)
}

#[test]
fn test_inform() -> Result<()> {
  let factory = token_filter_factory(&["types", "stoptypes-1.txt"])?;
  let types = factory.get_stop_types();
  assert_eq!(2, types.len());

  let factory = token_filter_factory(&[
    "types",
    "stoptypes-1.txt, stoptypes-2.txt",
    "useWhitelist",
    "true",
  ])?;
  let types = factory.get_stop_types();
  assert_eq!(4, types.len());
  Ok(())
}

#[test]
fn test_creation_with_black_list() -> Result<()> {
  let factory = token_filter_factory(&["types", "stoptypes-1.txt, stoptypes-2.txt"])?;
  let input = CannedTokenStream::new(Vec::new());
  factory.create(input);
  Ok(())
}

#[test]
fn test_creation_with_white_list() -> Result<()> {
  let factory = token_filter_factory(&[
    "types",
    "stoptypes-1.txt, stoptypes-2.txt",
    "useWhitelist",
    "true",
  ])?;
  let input = CannedTokenStream::new(Vec::new());
  factory.create(input);
  Ok(())
}

// The factory requires a types file even if all other options use defaults.
#[test]
fn test_missing_types_parameter() {
  let Err(expected) = token_filter_factory(&[]) else {
    panic!("missing types accepted")
  };
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() {
  let Err(expected) = token_filter_factory(&["types", "stoptypes-1.txt", "bogusArg", "bogusValue"])
  else {
    panic!("accepted bogus parameter")
  };
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
}
