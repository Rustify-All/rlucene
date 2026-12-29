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
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::knn_byte_vector_field::KnnByteVectorField;
use crate::core::document::knn_float_vector_field::KnnFloatVectorField;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::index::BytesRef;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::search::field_value_hit_queue::TopFieldScoreDoc;
use crate::core::search::query::Query;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::top_docs::TopDocsLike;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::queries::function::function_query::FunctionQuery;
use crate::queries::function::valuesource::byte_knn_vector_field_source::ByteKnnVectorFieldSource;
use crate::queries::function::valuesource::byte_vector_similarity_function::ByteVectorSimilarityFunction;
use crate::queries::function::valuesource::const_knn_byte_vector_value_source::ConstKnnByteVectorValueSource;
use crate::queries::function::valuesource::const_knn_float_value_source::ConstKnnFloatValueSource;
use crate::queries::function::valuesource::float_knn_vector_field_source::FloatKnnVectorFieldSource;
use crate::queries::function::valuesource::float_vector_similarity_function::FloatVectorSimilarityFunction;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::{
  expect_panic, new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy,
  new_searcher, random, usually,
};
use std::sync::LazyLock;

struct TestKnnVectorSimilarityFunctions;

const DOCUMENTS: [&str; 2] = ["1", "2"];
static SEARCHER: LazyLock<DefaultIndexSearchCR> = LazyLock::new(|| {
  TestKnnVectorSimilarityFunctions::before_class()
    .expect("create the KnnVectorSimilarityFunctions test index")
});

impl TestKnnVectorSimilarityFunctions {
  fn before_class() -> Result<DefaultIndexSearchCR> {
    let mut random = random();
    let dir = new_directory_shared(&mut random)?;
    let analyzer = MockAnalyzer::new(&mut random);
    let mut iw_config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    iw_config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let iw = RandomIndexWriter::with_config(&mut random, dir, iw_config);

    let mut document = Document::new();
    document.add(StringField::from_string("id", "1", Store::No)?);
    document.add(SortedDocValuesField::new("id", BytesRef::from_string("1")));
    document.add(KnnFloatVectorField::new("knnFloatField1", [1.0, 2.0, 3.0])?);
    document.add(KnnFloatVectorField::new("knnFloatField2", [5.2, 3.2, 3.1])?);
    // Only the first document has knnFloatField3 and knnByteField3.
    document.add(KnnFloatVectorField::new("knnFloatField3", [1.0, 1.0, 1.0])?);
    document.add(KnnByteVectorField::new("knnByteField3", [1, 1, 1])?);
    document.add(KnnByteVectorField::new("knnByteField1", [1, 2, 3])?);
    document.add(KnnByteVectorField::new("knnByteField2", [4, 2, 3])?);
    iw.add_document(&mut random, document)?;
    if usually(&mut random) {
      iw.commit(&mut random)?;
    }
    let mut document2 = Document::new();
    document2.add(StringField::from_string("id", "2", Store::No)?);
    document2.add(SortedDocValuesField::new("id", BytesRef::from_string("2")));
    document2.add(KnnFloatVectorField::new("knnFloatField1", [1.0, 2.0, 3.0])?);
    document2.add(KnnFloatVectorField::new("knnFloatField2", [5.2, 3.2, 3.1])?);
    document2.add(KnnByteVectorField::new("knnByteField1", [1, 2, 3])?);
    document2.add(KnnByteVectorField::new("knnByteField2", [4, 2, 3])?);
    iw.add_document(&mut random, document2)?;
    let reader = iw.get_reader(&mut random)?;
    let searcher = new_searcher(&mut random, reader)?;
    iw.close(&mut random)?;
    Ok(searcher)
  }
}

#[test]
fn vector_similarity_float_constant_vectors_should_return_float_similarity() -> Result<()> {
  let v1 = ConstKnnFloatValueSource::new([1.0, 2.0, 3.0])?;
  let v2 = ConstKnnFloatValueSource::new([5.0, 4.0, 1.0])?;
  assert_hits(
    FunctionQuery::new(FloatVectorSimilarityFunction::new(
      VectorSimilarityFunction::Euclidean,
      v1,
      v2,
    )),
    [0.04, 0.04],
  )
}

#[test]
fn vector_similarity_byte_constant_vectors_should_return_float_similarity() -> Result<()> {
  let v1 = ConstKnnByteVectorValueSource::new([1, 2, 3]);
  let v2 = ConstKnnByteVectorValueSource::new([2, 5, 6]);
  assert_hits(
    FunctionQuery::new(ByteVectorSimilarityFunction::new(
      VectorSimilarityFunction::Euclidean,
      v1,
      v2,
    )),
    [0.05, 0.05],
  )
}

#[test]
fn vector_similarity_float_field_vectors_should_return_float_similarity() -> Result<()> {
  let v1 = FloatKnnVectorFieldSource::new("knnFloatField1");
  let v2 = FloatKnnVectorFieldSource::new("knnFloatField2");
  assert_hits(
    FunctionQuery::new(FloatVectorSimilarityFunction::new(
      VectorSimilarityFunction::Euclidean,
      v1,
      v2,
    )),
    [0.049776014, 0.049776014],
  )
}

#[test]
fn vector_similarity_byte_field_vectors_should_return_float_similarity() -> Result<()> {
  let v1 = ByteKnnVectorFieldSource::new("knnByteField1");
  let v2 = ByteKnnVectorFieldSource::new("knnByteField2");
  assert_hits(
    FunctionQuery::new(ByteVectorSimilarityFunction::new(
      VectorSimilarityFunction::Euclidean,
      v1,
      v2,
    )),
    [0.1, 0.1],
  )
}

#[test]
fn vector_similarity_float_const_and_float_field_vectors_should_return_float_similarity()
-> Result<()> {
  let v1 = ConstKnnFloatValueSource::new([1.0, 2.0, 4.0])?;
  let v2 = FloatKnnVectorFieldSource::new("knnFloatField1");
  assert_hits(
    FunctionQuery::new(FloatVectorSimilarityFunction::new(
      VectorSimilarityFunction::Euclidean,
      v1,
      v2,
    )),
    [0.5, 0.5],
  )
}

#[test]
fn vector_similarity_byte_const_and_byte_field_vectors_should_return_float_similarity() -> Result<()>
{
  let v1 = ConstKnnByteVectorValueSource::new([1, 2, 4]);
  let v2 = ByteKnnVectorFieldSource::new("knnByteField1");
  assert_hits(
    FunctionQuery::new(ByteVectorSimilarityFunction::new(
      VectorSimilarityFunction::Euclidean,
      v1,
      v2,
    )),
    [0.5, 0.5],
  )
}

#[test]
fn vector_similarity_missing_float_vector_field_should_return_zero() -> Result<()> {
  let v1 = ConstKnnFloatValueSource::new([2.0, 1.0, 1.0])?;
  let v2 = FloatKnnVectorFieldSource::new("knnFloatField3");
  assert_hits(
    FunctionQuery::new(FloatVectorSimilarityFunction::new(
      VectorSimilarityFunction::Euclidean,
      v1,
      v2,
    )),
    [0.5, 0.0],
  )
}

#[test]
fn vector_similarity_missing_byte_vector_field_should_return_zero() -> Result<()> {
  let v1 = ConstKnnByteVectorValueSource::new([2, 1, 1]);
  let v2 = ByteKnnVectorFieldSource::new("knnByteField3");
  assert_hits(
    FunctionQuery::new(ByteVectorSimilarityFunction::new(
      VectorSimilarityFunction::Euclidean,
      v1,
      v2,
    )),
    [0.5, 0.0],
  )
}

#[test]
fn vector_similarity_two_vectors_with_different_dimensions_should_raise_exception() -> Result<()> {
  let v1 = ConstKnnByteVectorValueSource::new([1, 2, 3, 4]);
  let v2 = ByteKnnVectorFieldSource::new("knnByteField1");
  let query = FunctionQuery::new(ByteVectorSimilarityFunction::new(
    VectorSimilarityFunction::Euclidean,
    v1,
    v2,
  ));
  expect_panic(|| SEARCHER.search(query, 10));

  let v1 = ConstKnnFloatValueSource::new([1.0, 2.0])?;
  let v2 = FloatKnnVectorFieldSource::new("knnFloatField1");
  let query = FunctionQuery::new(FloatVectorSimilarityFunction::new(
    VectorSimilarityFunction::Euclidean,
    v1,
    v2,
  ));
  expect_panic(|| SEARCHER.search(query, 10));
  Ok(())
}

#[test]
fn vector_similarity_byte_and_float_vectors_should_raise_exception() -> Result<()> {
  let v1 = ConstKnnByteVectorValueSource::new([1, 2, 3]);
  let v2 = ByteKnnVectorFieldSource::new("knnByteField1");
  let query = FunctionQuery::new(FloatVectorSimilarityFunction::new(
    VectorSimilarityFunction::Euclidean,
    v1,
    v2,
  ));
  assert!(matches!(
    SEARCHER.search(query, 10),
    Err(error) if matches!(error.kind(), LuceneErrorKind::UnsupportedOperation(_))
  ));

  let v1 = ConstKnnByteVectorValueSource::new([1, 2, 3]);
  let v2 = FloatKnnVectorFieldSource::new("knnFloatField1");
  let query = FunctionQuery::new(ByteVectorSimilarityFunction::new(
    VectorSimilarityFunction::Euclidean,
    v1,
    v2,
  ));
  assert!(matches!(
    SEARCHER.search(query, 10),
    Err(error) if matches!(error.kind(), LuceneErrorKind::UnsupportedOperation(_))
  ));
  Ok(())
}

#[test]
fn vector_similarity_wrong_field_type_should_raise_exception() -> Result<()> {
  let v1 = ByteKnnVectorFieldSource::new("knnByteField1");
  let v2 = ByteKnnVectorFieldSource::new("knnFloatField2");
  let query = FunctionQuery::new(ByteVectorSimilarityFunction::new(
    VectorSimilarityFunction::Euclidean,
    v1,
    v2,
  ));
  assert!(matches!(
    SEARCHER.search(query, 10),
    Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalState(_))
  ));

  let v1 = FloatKnnVectorFieldSource::new("knnByteField1");
  let v2 = FloatKnnVectorFieldSource::new("knnFloatField2");
  let query = FunctionQuery::new(FloatVectorSimilarityFunction::new(
    VectorSimilarityFunction::Euclidean,
    v1,
    v2,
  ));
  assert!(matches!(
    SEARCHER.search(query, 10),
    Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalState(_))
  ));

  let v1 = FloatKnnVectorFieldSource::new("id");
  let v2 = FloatKnnVectorFieldSource::new("knnFloatField2");
  let query = FunctionQuery::new(FloatVectorSimilarityFunction::new(
    VectorSimilarityFunction::Euclidean,
    v1,
    v2,
  ));
  assert!(matches!(
    SEARCHER.search(query, 10),
    Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalState(_))
  ));
  Ok(())
}

fn assert_hits(query: FunctionQuery, scores: [f32; 2]) -> Result<()> {
  let q: Query = query.into();
  let mut expected = Vec::with_capacity(scores.len());
  let mut expected_docs = Vec::with_capacity(scores.len());
  for (i, score) in scores.into_iter().enumerate() {
    expected_docs.push(i as i32);
    expected.push(TopFieldScoreDoc::Score(ScoreDoc::new(i as i32, score)));
  }
  let docs = SEARCHER.search_with_sort_score(
    q.clone(),
    DOCUMENTS.len(),
    Sort::with_fields([SortField::new(Some("id"), SortFieldType::String)?])?,
    true,
  )?;
  CheckHits::check_hits_query(&q, &expected, docs.score_docs(), &expected_docs)?;

  Ok(())
}
