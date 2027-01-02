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
use super::super::SynonymTestAnalyzer;
use crate::analysis::common::analysis_impl::synonym::word2vec::{
  word2vec_model::Word2VecModel, word2vec_synonym_filter::Word2VecSynonymFilter,
  word2vec_synonym_provider::Word2VecSynonymProvider,
};
use crate::core::analysis::analyzer::TokenStreamComponents;
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::index::BytesRef;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::term_and_vector::TermAndVector;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_analyzes_to2;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestWord2VecSynonymFilter;
// The threshold admits four neighbors of "a". All four share its offsets and position and carry
// the synonym type.
#[test]
fn synonym_expansion_one_candidate_should_be_expanded_within_threshold() -> Result<()> {
  let max_synonym_per_term = 10;
  let min_accepted_similarity = 0.9;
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
  let synonym_provider = Word2VecSynonymProvider::new(model)?;
  let mut a = get_analyzer(
    synonym_provider,
    max_synonym_per_term,
    min_accepted_similarity,
  );
  assert_analyzes_to2(
    &mut random(),
    &a,
    "pre a post",
    &["pre", "a", "d", "e", "c", "b", "post"],
    Some(&[0, 4, 4, 4, 4, 4, 6]),
    Some(&[3, 5, 5, 5, 5, 5, 10]),
    Some(&[
      "word", "word", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "word",
    ]),
    Some(&[1, 1, 0, 0, 0, 0, 1]),
    Some(&[1, 1, 1, 1, 1, 1, 1]),
  )?;
  a.close()
}

// Limit the same high-scoring neighbors to the two nearest terms, "d" and "e".
#[test]
fn synonym_expansion_one_candidate_should_be_expanded_with_top_k_synonyms() -> Result<()> {
  let max_synonym_per_term = 2;
  let min_accepted_similarity = 0.9;
  let mut model = Word2VecModel::new(5, 2)?;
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
  let synonym_provider = Word2VecSynonymProvider::new(model)?;
  let mut a = get_analyzer(
    synonym_provider,
    max_synonym_per_term,
    min_accepted_similarity,
  );
  assert_analyzes_to2(
    &mut random(),
    &a,
    "pre a post",
    &["pre", "a", "d", "e", "post"],
    Some(&[0, 4, 4, 4, 6]),
    Some(&[3, 5, 5, 5, 10]),
    Some(&["word", "word", "SYNONYM", "SYNONYM", "word"]),
    Some(&[1, 1, 0, 0, 1]),
    Some(&[1, 1, 1, 1, 1]),
  )?;
  a.close()
}

// Drain all neighbors of "a" before advancing to "post". Its own synonym "after" must inherit the
// new offsets.
#[test]
fn synonym_expansion_two_candidates_should_both_be_expanded() -> Result<()> {
  let mut model = Word2VecModel::new(8, 2)?;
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
    vec![1.0, 10.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("post"),
    vec![-10.0, -11.0],
  ))?;
  model.add_term_and_vector(TermAndVector::new(
    BytesRef::from_string("after"),
    vec![-8.0, -10.0],
  ))?;
  let synonym_provider = Word2VecSynonymProvider::new(model)?;
  let mut a = get_analyzer(synonym_provider, 10, 0.9);
  assert_analyzes_to2(
    &mut random(),
    &a,
    "pre a post",
    &["pre", "a", "d", "e", "c", "b", "post", "after"],
    Some(&[0, 4, 4, 4, 4, 4, 6, 6]),
    Some(&[3, 5, 5, 5, 5, 5, 10, 10]),
    Some(&[
      "word", "word", "SYNONYM", "SYNONYM", "SYNONYM", "SYNONYM", "word", "SYNONYM",
    ]),
    Some(&[1, 1, 0, 0, 0, 0, 1, 0]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1]),
  )?;
  a.close()
}

// No neighbor reaches the minimum score. All three input tokens must keep their types and
// increments.
#[test]
fn synonym_expansion_for_min_accepted_similarity_should_expand_to_none_synonyms() -> Result<()> {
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
    BytesRef::from_string("f"),
    vec![-1.0, -10.0],
  ))?;
  let synonym_provider = Word2VecSynonymProvider::new(model)?;
  let mut a = get_analyzer(synonym_provider, 10, 0.8);
  assert_analyzes_to2(
    &mut random(),
    &a,
    "pre a post",
    &["pre", "a", "post"],
    Some(&[0, 4, 6]),
    Some(&[3, 5, 10]),
    Some(&["word", "word", "word"]),
    Some(&[1, 1, 1]),
    Some(&[1, 1, 1]),
  )?;
  a.close()
}

fn get_analyzer(
  synonym_provider: Word2VecSynonymProvider,
  max_synonyms_per_term: usize,
  min_accepted_similarity: f32,
) -> SynonymTestAnalyzer<impl Fn() -> Result<TokenStreamComponents>> {
  let synonym_provider = Arc::new(synonym_provider);
  SynonymTestAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    // Share the provider across component chains. Each filter needs its own saved token and
    // pending synonyms.
    let syn_filter = Word2VecSynonymFilter::new(
      tokenizer,
      synonym_provider.clone(),
      max_synonyms_per_term,
      min_accepted_similarity,
    );
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(syn_filter)),
      None,
    ))
  })
}
