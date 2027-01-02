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
use crate::analysis::common::analysis_impl::synonym::word2vec::{
  word2vec_synonym_filter_factory::Word2VecSynonymFilterFactory,
  word2vec_synonym_provider::Word2VecSynonymProvider,
};
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use std::path::Path;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestWord2VecSynonymFilterFactory;

const WORD2VEC_MODEL_FILE: &str = "word2vec-model.zip";

fn token_filter_factory(
  args: &[&str],
) -> Result<Word2VecSynonymFilterFactory<Arc<Word2VecSynonymProvider>>> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory");
  token_filter_factory_with_loader(Word2VecSynonymFilterFactory::new, loader, args)
}

#[test]
fn test_inform() -> Result<()> {
  let loader = Path::new(file!())
    .parent()
    .expect("test resource directory");
  assert!(loader.is_dir(), "model resource directory is missing");
  let factory =
    token_filter_factory(&["model", WORD2VEC_MODEL_FILE, "minAcceptedSimilarity", "0.7"])?;
  // The loaded factory exposes a provider by reference. Obtaining that reference verifies the
  // resource-loading step.
  let _synonym_provider: &Word2VecSynonymProvider = factory.get_synonym_provider();
  Ok(())
}

// An explicit format and search settings cannot replace the required model resource name.
#[test]
fn missing_required_argument_should_throw_exception() {
  let expected = token_filter_factory(&[
    "format",
    "dl4j",
    "minAcceptedSimilarity",
    "0.7",
    "maxSynonymsPerTerm",
    "10",
  ])
  .err()
  .expect("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .contains("Configuration Error: missing parameter 'model'")
  );
}

// The error reports the normalized format name used for dispatch.
#[test]
fn unsupported_model_format_should_throw_exception() {
  let expected = token_filter_factory(&["model", WORD2VEC_MODEL_FILE, "format", "bogusValue"])
    .err()
    .expect("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .contains("Model format 'BOGUSVALUE' not supported")
  );
}

#[test]
fn bogus_argument_should_throw_exception() {
  let expected = token_filter_factory(&["model", WORD2VEC_MODEL_FILE, "bogusArg", "bogusValue"])
    .err()
    .expect("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(expected.to_string().contains("Unknown parameters"));
}

// Check both ends of the similarity range and reject nonpositive limits on the number of
// synonyms.
#[test]
fn illegal_arguments_should_throw_exception() {
  let expected = token_filter_factory(&[
    "model",
    WORD2VEC_MODEL_FILE,
    "minAcceptedSimilarity",
    "2",
    "maxSynonymsPerTerm",
    "10",
  ])
  .err()
  .expect("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .contains("minAcceptedSimilarity must be in the range (0, 1]. Found: 2")
  );
  let expected = token_filter_factory(&[
    "model",
    WORD2VEC_MODEL_FILE,
    "minAcceptedSimilarity",
    "0",
    "maxSynonymsPerTerm",
    "10",
  ])
  .err()
  .expect("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .contains("minAcceptedSimilarity must be in the range (0, 1]. Found: 0")
  );
  // With a valid similarity threshold, isolate failures in the requested neighbor count.
  let expected = token_filter_factory(&[
    "model",
    WORD2VEC_MODEL_FILE,
    "minAcceptedSimilarity",
    "0.7",
    "maxSynonymsPerTerm",
    "-1",
  ])
  .err()
  .expect("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .contains("maxSynonymsPerTerm must be a positive integer greater than 0. Found: -1")
  );
  let expected = token_filter_factory(&[
    "model",
    WORD2VEC_MODEL_FILE,
    "minAcceptedSimilarity",
    "0.7",
    "maxSynonymsPerTerm",
    "0",
  ])
  .err()
  .expect("invalid arguments");
  assert!(matches!(
    expected.kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(
    expected
      .to_string()
      .contains("maxSynonymsPerTerm must be a positive integer greater than 0. Found: 0")
  );
}
