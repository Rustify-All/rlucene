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
  word2vec_model::Word2VecModel, word2vec_synonym_provider::Word2VecSynonymProvider,
};
use crate::core::index::BytesRef;
use crate::core::util::error::lucene_error::LuceneErrorKind;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::term_and_vector::TermAndVector;
use crate::test_framework::core::util::lucene_test_case::{new_bytes_ref_from_string, random};

#[allow(dead_code)] // for quick search
struct TestWord2VecSynonymProvider;

const MAX_SYNONYMS_PER_TERM: usize = 10;
const MIN_ACCEPTED_SIMILARITY: f32 = 0.85;

fn new_unit() -> Result<Word2VecSynonymProvider> {
  let mut model = Word2VecModel::new(2, 3)?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("a"),
    vec![0.24, 0.78, 0.28],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("b"),
    vec![0.44, 0.01, 0.81],
  ))?;

  Word2VecSynonymProvider::new(model)
}

// An absent argument is an error. A supplied term can instead have an empty result.
#[test]
fn get_synonyms_null_token_should_throw_exception() -> Result<()> {
  let unit = new_unit()?;
  let err = unit
    .get_synonyms(None, MAX_SYNONYMS_PER_TERM, MIN_ACCEPTED_SIMILARITY)
    .expect_err("null term");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

// The normalized vectors for "a" and "d" point in the same direction. Keep "d" first, omit "a"
// itself and drop "f" below the threshold.
#[test]
fn get_synonyms_should_return_synonyms_based_on_min_accepted_similarity() -> Result<()> {
  let _unit = new_unit()?;
  let mut model = Word2VecModel::new(6, 2)?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("a"),
    vec![10.0, 10.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("b"),
    vec![10.0, 8.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("c"),
    vec![9.0, 10.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("d"),
    vec![1.0, 1.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("e"),
    vec![99.0, 101.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("f"),
    vec![-1.0, 10.0],
  ))?;
  let unit = Word2VecSynonymProvider::new(model)?;
  let input_term = BytesRef::from_string("a");
  let expected_synonyms = ["d", "e", "c", "b"];
  let actual_synonyms_results =
    unit.get_synonyms(&input_term, MAX_SYNONYMS_PER_TERM, MIN_ACCEPTED_SIMILARITY)?;
  assert_eq!(4, actual_synonyms_results.len());
  for (i, term) in expected_synonyms.iter().enumerate() {
    assert_eq!(BytesRef::from_string(term), actual_synonyms_results[i].term);
  }
  Ok(())
}

// Vectors with the same direction but different magnitudes should receive a similarity score
// close to one.
#[test]
fn get_synonyms_should_return_synonyms_boost() -> Result<()> {
  let _unit = new_unit()?;
  let mut model = Word2VecModel::new(3, 2)?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("a"),
    vec![10.0, 10.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("b"),
    vec![1.0, 1.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("c"),
    vec![99.0, 101.0],
  ))?;
  let unit = Word2VecSynonymProvider::new(model)?;
  let input_term = BytesRef::from_string("a");

  let actual_synonyms_results =
    unit.get_synonyms(&input_term, MAX_SYNONYMS_PER_TERM, MIN_ACCEPTED_SIMILARITY)?;
  let expected_first_synonym_term = BytesRef::from_string("b");
  let expected_first_synonym_boost = 1.0;
  assert_eq!(expected_first_synonym_term, actual_synonyms_results[0].term);
  assert!(
    (expected_first_synonym_boost - f64::from(actual_synonyms_results[0].boost)).abs()
      <= f64::from(0.001_f32)
  );
  Ok(())
}

// Opposite and orthogonal vectors fall below the threshold. The query term must not appear as its
// own synonym.
#[test]
fn no_synonyms_within_accepted_similarity_should_return_no_synonyms() -> Result<()> {
  let _unit = new_unit()?;
  let mut model = Word2VecModel::new(4, 2)?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("a"),
    vec![10.0, 10.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("b"),
    vec![-10.0, -8.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("c"),
    vec![-9.0, -10.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("d"),
    vec![6.0, -6.0],
  ))?;
  let unit = Word2VecSynonymProvider::new(model)?;
  let input_term: BytesRef<Vec<u8>> = new_bytes_ref_from_string(&mut random(), "a")?;

  let actual_synonyms_results =
    unit.get_synonyms(&input_term, MAX_SYNONYMS_PER_TERM, MIN_ACCEPTED_SIMILARITY)?;
  assert_eq!(0, actual_synonyms_results.len());
  Ok(())
}

// Check individual components after normalization, including the negative first component of "f".
#[test]
fn test_model_should_return_normalized_vectors() -> Result<()> {
  let _unit = new_unit()?;
  let mut model = Word2VecModel::new(4, 2)?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("a"),
    vec![10.0, 10.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("b"),
    vec![10.0, 8.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("c"),
    vec![9.0, 10.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("f"),
    vec![-1.0, 10.0],
  ))?;
  let vector_id_a = model
    .vector_value_by_term(&BytesRef::from_string("a"))?
    .expect("vector a");
  let vector_id_f = model
    .vector_value_by_term(&BytesRef::from_string("f"))?
    .expect("vector f");
  #[allow(
    clippy::approx_constant,
    reason = "Keep the rounded test values from TestWord2VecSynonymProvider"
  )]
  for (expected, actual) in [
    ([0.70710, 0.70710], vector_id_a),
    ([-0.0995, 0.99503], vector_id_f),
  ] {
    assert_eq!(expected.len(), actual.len());
    for (x, y) in expected.iter().zip(actual) {
      assert!((x - y).abs() <= 0.001);
    }
  }
  Ok(())
}

// Verify the Euclidean norm of the normalized vector independently of the neighbor search.
#[test]
fn normalized_vector_should_return_module1() -> Result<()> {
  let _unit = new_unit()?;
  let synonym_term = TermAndVector::new(BytesRef::from_string("a"), vec![10.0, 10.0]);
  let synonym_term = synonym_term.normalize_vector()?;
  let vector = synonym_term.vector;
  let mut len = 0.0;
  for value in vector {
    len += value * value;
  }
  assert!((1.0 - f64::from(len).sqrt()).abs() <= f64::from(0.0001_f32));
  Ok(())
}
