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
use super::parent_block_join_knn_vector_query_test_case::ParentBlockJoinKnnVectorQueryTestCase;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::fields::Fields;
use crate::core::document::knn_float_vector_field::KnnFloatVectorField;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::term::Term;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::term_query::TermQuery;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::join::{
  DiversifyingChildrenByteKnnVectorQuery, DiversifyingChildrenFloatKnnVectorQuery,
  QueryBitSetProducer,
};
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_merge_policy_with_mock_mp, new_searcher, new_string_field, random,
};
use std::collections::HashMap;
use std::sync::Arc;

struct TestParentBlockJoinFloatKnnVectorQuery;

#[test]
fn test_empty_index() -> Result<()> {
  TestParentBlockJoinFloatKnnVectorQuery.test_empty_index()
}

#[test]
fn test_index_with_no_vectors_nor_parents() -> Result<()> {
  TestParentBlockJoinFloatKnnVectorQuery.test_index_with_no_vectors_nor_parents()
}

#[test]
fn test_index_with_no_parents() -> Result<()> {
  TestParentBlockJoinFloatKnnVectorQuery.test_index_with_no_parents()
}

#[test]
fn test_filter_with_no_vector_matches() -> Result<()> {
  TestParentBlockJoinFloatKnnVectorQuery.test_filter_with_no_vector_matches()
}

#[test]
fn test_scoring_with_multiple_children() -> Result<()> {
  TestParentBlockJoinFloatKnnVectorQuery.test_scoring_with_multiple_children()
}

#[test]
fn test_skewed_index() -> Result<()> {
  TestParentBlockJoinFloatKnnVectorQuery.test_skewed_index()
}

#[test]
fn test_timeout() -> Result<()> {
  TestParentBlockJoinFloatKnnVectorQuery.test_timeout()
}

impl ParentBlockJoinKnnVectorQueryTestCase for TestParentBlockJoinFloatKnnVectorQuery {
  fn get_parent_join_knn_query(
    &self,
    field_name: &str,
    query_vector: Vec<f32>,
    child_filter: Option<Query>,
    k: usize,
    parent_bit_set: Option<QueryBitSetProducer>,
  ) -> Result<Query> {
    Ok(
      DiversifyingChildrenFloatKnnVectorQuery::new(
        field_name,
        query_vector,
        child_filter,
        k,
        parent_bit_set,
      )?
      .into(),
    )
  }

  fn get_knn_vector_field(&self, name: &str, vector: Vec<f32>) -> Result<Fields> {
    Ok(KnnFloatVectorField::new(name, vector)?.into())
  }

  fn get_knn_vector_field_with_similarity(
    &self,
    name: &str,
    vector: Vec<f32>,
    vector_similarity_function: VectorSimilarityFunction,
  ) -> Result<Fields> {
    Ok(
      KnnFloatVectorField::with_similarity_function(name, vector, vector_similarity_function)?
        .into(),
    )
  }
}

#[test]
fn test_vector_encoding_mismatch() -> Result<()> {
  let case = TestParentBlockJoinFloatKnnVectorQuery;
  let mut random = random();
  let d = new_directory_shared(&mut random)?;
  {
    let mut config = IndexWriterConfig::new()?;
    config.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
    let w = IndexWriter::new(d.clone(), config)?;
    let mut field_types = HashMap::new();
    let mut to_add = Vec::new();
    let mut doc = Document::new();
    doc.add(case.get_knn_vector_field_with_similarity(
      "field",
      vec![1.0, 1.0],
      VectorSimilarityFunction::Cosine,
    )?);
    to_add.push(doc);
    to_add.push(case.make_parent(&mut random, &[1], &mut field_types)?);
    w.add_documents(to_add)?;
    w.close()?;
  }
  let reader = Arc::new(directory_reader::open(d.clone())?);
  let searcher = new_searcher(&mut random, reader.clone())?;
  let parent_filter = TestParentBlockJoinFloatKnnVectorQuery::parent_filter(&reader)?;
  let kvq =
    DiversifyingChildrenByteKnnVectorQuery::new("field", vec![1, 2], None, 2, Some(parent_filter))?;
  assert!(matches!(searcher.search(kvq, 3), Err(error) if error.is_illegal_state_error()));
  reader.close()?;
  d.close()
}

#[test]
fn test_score_cosine() -> Result<()> {
  let case = TestParentBlockJoinFloatKnnVectorQuery;
  let mut random = random();
  let d = new_directory_shared(&mut random)?;
  {
    let mut config = IndexWriterConfig::new()?;
    config.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
    let w = IndexWriter::new(d.clone(), config)?;
    let mut field_types = HashMap::new();
    for j in 1..=5 {
      let mut to_add = Vec::new();
      let mut doc = Document::new();
      doc.add(case.get_knn_vector_field_with_similarity(
        "field",
        vec![j as f32, (j * j) as f32],
        VectorSimilarityFunction::Cosine,
      )?);
      doc.add(new_string_field(
        &mut random,
        "id",
        j.to_string(),
        Store::Yes,
        &mut field_types,
      )?);
      to_add.push(doc);
      to_add.push(case.make_parent(&mut random, &[j], &mut field_types)?);
      w.add_documents(to_add)?;
    }
    w.close()?;
  }
  let reader = Arc::new(directory_reader::open(d.clone())?);
  assert_eq!(1, reader.clone().get_context()?.leaves()?.len());
  let searcher = IndexSearcher::new(reader.clone().get_context()?)?;
  let parent_filter =
    TestParentBlockJoinFloatKnnVectorQuery::parent_filter(searcher.get_index_reader())?;
  let query = DiversifyingChildrenFloatKnnVectorQuery::new(
    "field",
    vec![2.0, 3.0],
    None,
    3,
    Some(parent_filter),
  )?;
  // score0 = ((2,3) * (1, 1) = 5) / (||2, 3|| * ||1, 1|| = sqrt(26)), then
  // normalized by (1 + x) /2.
  let score0 = ((1.0
    + (2.0 * 1.0 + 3.0 * 1.0) / ((2.0_f64 * 2.0 + 3.0 * 3.0) * (1.0 * 1.0 + 1.0 * 1.0)).sqrt())
    / 2.0) as f32;

  // score1 = ((2,3) * (2, 4) = 16) / (||2, 3|| * ||2, 4|| = sqrt(260)), then
  // normalized by (1 + x) /2
  let score1 = ((1.0
    + (2.0 * 2.0 + 3.0 * 4.0) / ((2.0_f64 * 2.0 + 3.0 * 3.0) * (2.0 * 2.0 + 4.0 * 4.0)).sqrt())
    / 2.0) as f32;

  case.assert_scorer_results(&searcher, query.into(), &[score0, score1], &["1", "2"], 2)?;
  reader.close()?;
  d.close()
}
#[test]
fn test_to_string() -> Result<()> {
  let case = TestParentBlockJoinFloatKnnVectorQuery;
  // test without filter
  let query = case.get_parent_join_knn_query("field", vec![0.0, 1.0], None, 10, None)?;
  assert_eq!(
    "DiversifyingChildrenFloatKnnVectorQuery:field[0.0,...][10]",
    query.to_string("ignored")?,
  );

  // test with filter
  let filter = TermQuery::new(Term::from_text("id", "text"));
  let query =
    case.get_parent_join_knn_query("field", vec![0.0, 1.0], Some(filter.into()), 10, None)?;
  assert_eq!(
    "DiversifyingChildrenFloatKnnVectorQuery:field[0.0,...][10][id:text]",
    query.to_string("ignored")?,
  );
  Ok(())
}
