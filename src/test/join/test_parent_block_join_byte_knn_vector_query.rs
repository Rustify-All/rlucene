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
use crate::core::document::fields::Fields;
use crate::core::document::knn_byte_vector_field::KnnByteVectorField;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::term::Term;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::term_query::TermQuery;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::join::{
  DiversifyingChildrenByteKnnVectorQuery, DiversifyingChildrenFloatKnnVectorQuery,
  QueryBitSetProducer,
};
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_merge_policy_with_mock_mp, new_searcher, random,
};
use std::collections::HashMap;
use std::sync::Arc;

struct TestParentBlockJoinByteKnnVectorQuery;

#[test]
fn test_empty_index() -> Result<()> {
  TestParentBlockJoinByteKnnVectorQuery.test_empty_index()
}

#[test]
fn test_index_with_no_vectors_nor_parents() -> Result<()> {
  TestParentBlockJoinByteKnnVectorQuery.test_index_with_no_vectors_nor_parents()
}

#[test]
fn test_index_with_no_parents() -> Result<()> {
  TestParentBlockJoinByteKnnVectorQuery.test_index_with_no_parents()
}

#[test]
fn test_filter_with_no_vector_matches() -> Result<()> {
  TestParentBlockJoinByteKnnVectorQuery.test_filter_with_no_vector_matches()
}

#[test]
fn test_scoring_with_multiple_children() -> Result<()> {
  TestParentBlockJoinByteKnnVectorQuery.test_scoring_with_multiple_children()
}

#[test]
fn test_skewed_index() -> Result<()> {
  TestParentBlockJoinByteKnnVectorQuery.test_skewed_index()
}

#[test]
fn test_timeout() -> Result<()> {
  TestParentBlockJoinByteKnnVectorQuery.test_timeout()
}

impl ParentBlockJoinKnnVectorQueryTestCase for TestParentBlockJoinByteKnnVectorQuery {
  fn get_parent_join_knn_query(
    &self,
    field_name: &str,
    query_vector: Vec<f32>,
    child_filter: Option<Query>,
    k: usize,
    parent_bit_set: Option<QueryBitSetProducer>,
  ) -> Result<Query> {
    Ok(
      DiversifyingChildrenByteKnnVectorQuery::new(
        field_name,
        from_float(&query_vector),
        child_filter,
        k,
        parent_bit_set,
      )?
      .into(),
    )
  }

  fn get_knn_vector_field(&self, name: &str, vector: Vec<f32>) -> Result<Fields> {
    Ok(KnnByteVectorField::new(name, from_float(&vector))?.into())
  }

  fn get_knn_vector_field_with_similarity(
    &self,
    name: &str,
    vector: Vec<f32>,
    vector_similarity_function: VectorSimilarityFunction,
  ) -> Result<Fields> {
    Ok(
      KnnByteVectorField::with_similarity_function(
        name,
        from_float(&vector),
        vector_similarity_function,
      )?
      .into(),
    )
  }
}

#[test]
fn test_vector_encoding_mismatch() -> Result<()> {
  let case = TestParentBlockJoinByteKnnVectorQuery;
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
  let parent_filter = TestParentBlockJoinByteKnnVectorQuery::parent_filter(&reader)?;
  let kvq = DiversifyingChildrenFloatKnnVectorQuery::new(
    "field",
    vec![1.0, 2.0],
    None,
    2,
    Some(parent_filter),
  )?;
  assert!(matches!(searcher.search(kvq, 3), Err(error) if error.is_illegal_state_error()));
  reader.close()?;
  d.close()
}

#[test]
fn test_to_string() -> Result<()> {
  let case = TestParentBlockJoinByteKnnVectorQuery;
  // test without filter
  let query = case.get_parent_join_knn_query("field", vec![0.0, 1.0], None, 10, None)?;
  assert_eq!(
    "DiversifyingChildrenByteKnnVectorQuery:field[0,...][10]",
    query.to_string("ignored")?,
  );

  // test with filter
  let filter = TermQuery::new(Term::from_text("id", "text"));
  let query =
    case.get_parent_join_knn_query("field", vec![0.0, 1.0], Some(filter.into()), 10, None)?;
  assert_eq!(
    "DiversifyingChildrenByteKnnVectorQuery:field[0,...][10][id:text]",
    query.to_string("ignored")?,
  );
  Ok(())
}

fn from_float(query_vector: &[f32]) -> Vec<u8> {
  let mut query = vec![0; query_vector.len()];
  for i in 0..query_vector.len() {
    debug_assert_eq!(query_vector[i], query_vector[i] as i8 as f32);
    query[i] = query_vector[i] as i8 as u8;
  }
  query
}
