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
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::{
  similarity_to_query_vector_f32, similarity_to_query_vector_u8,
};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  random,
};
use std::sync::LazyLock;

struct TestVectorSimilarityValuesSource;

static SEARCHER: LazyLock<DefaultIndexSearchCR> = LazyLock::new(|| {
  TestVectorSimilarityValuesSource::before_class()
    .expect("create the VectorSimilarityValuesSource test index")
});

impl TestVectorSimilarityValuesSource {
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
    document.add(KnnFloatVectorField::with_similarity_function(
      "knnFloatField2",
      [2.2, -3.2, -3.1],
      VectorSimilarityFunction::DotProduct,
    )?);
    document.add(KnnFloatVectorField::with_similarity_function(
      "knnFloatField3",
      [4.5, 10.3, -7.0],
      VectorSimilarityFunction::Cosine,
    )?);
    document.add(KnnFloatVectorField::with_similarity_function(
      "knnFloatField4",
      [-1.3, 1.0, 1.0],
      VectorSimilarityFunction::MaximumInnerProduct,
    )?);
    document.add(KnnFloatVectorField::new(
      "knnFloatField5",
      [-6.7, -1.0, -0.9],
    )?);
    document.add(KnnByteVectorField::new("knnByteField1", [106, 80, 127])?);
    document.add(KnnByteVectorField::with_similarity_function(
      "knnByteField2",
      [4, 2, 3],
      VectorSimilarityFunction::DotProduct,
    )?);
    document.add(KnnByteVectorField::with_similarity_function(
      "knnByteField3",
      [-121, -64, -1].map(|v: i8| v as u8),
      VectorSimilarityFunction::Cosine,
    )?);
    document.add(KnnByteVectorField::with_similarity_function(
      "knnByteField4",
      [-127, 127, 127].map(|v: i8| v as u8),
      VectorSimilarityFunction::MaximumInnerProduct,
    )?);
    iw.add_document(&mut random, document)?;

    let mut document2 = Document::new();
    document2.add(StringField::from_string("id", "2", Store::No)?);
    document2.add(SortedDocValuesField::new("id", BytesRef::from_string("2")));
    document2.add(KnnFloatVectorField::new("knnFloatField1", [1.0, 2.0, 3.0])?);
    document2.add(KnnFloatVectorField::with_similarity_function(
      "knnFloatField2",
      [-5.2, 8.7, 3.1],
      VectorSimilarityFunction::DotProduct,
    )?);
    document2.add(KnnFloatVectorField::with_similarity_function(
      "knnFloatField3",
      [0.2, -3.2, 3.1],
      VectorSimilarityFunction::Cosine,
    )?);
    document2.add(KnnFloatVectorField::new(
      "knnFloatField5",
      [2.0, 13.2, 9.1],
    )?);
    document2.add(KnnByteVectorField::new(
      "knnByteField1",
      [1, -2, -30].map(|v: i8| v as u8),
    )?);
    document2.add(KnnByteVectorField::with_similarity_function(
      "knnByteField2",
      [40, 21, 3],
      VectorSimilarityFunction::DotProduct,
    )?);
    document2.add(KnnByteVectorField::with_similarity_function(
      "knnByteField3",
      [9, 2, 3],
      VectorSimilarityFunction::Cosine,
    )?);
    document2.add(KnnByteVectorField::with_similarity_function(
      "knnByteField4",
      [14, 29, 31],
      VectorSimilarityFunction::MaximumInnerProduct,
    )?);
    iw.add_document(&mut random, document2)?;

    let mut document3 = Document::new();
    document3.add(StringField::from_string("id", "3", Store::No)?);
    document3.add(SortedDocValuesField::new("id", BytesRef::from_string("3")));
    document3.add(KnnFloatVectorField::new("knnFloatField1", [1.0, 2.0, 3.0])?);
    document3.add(KnnFloatVectorField::with_similarity_function(
      "knnFloatField2",
      [-8.0, 7.0, -6.0],
      VectorSimilarityFunction::DotProduct,
    )?);
    document3.add(KnnFloatVectorField::new("knnFloatField5", [5.2, 3.2, 3.1])?);
    document3.add(KnnByteVectorField::new(
      "knnByteField1",
      [-128, 0, 127].map(|v: i8| v as u8),
    )?);
    document3.add(KnnByteVectorField::with_similarity_function(
      "knnByteField2",
      [-1, -2, -3].map(|v: i8| v as u8),
      VectorSimilarityFunction::DotProduct,
    )?);
    document3.add(KnnByteVectorField::with_similarity_function(
      "knnByteField3",
      [4, 2, 3],
      VectorSimilarityFunction::Cosine,
    )?);
    document3.add(KnnByteVectorField::with_similarity_function(
      "knnByteField4",
      [-4, -2, -128].map(|v: i8| v as u8),
      VectorSimilarityFunction::MaximumInnerProduct,
    )?);
    document3.add(KnnByteVectorField::new(
      "knnByteField5",
      [-120, -2, 3].map(|v: i8| v as u8),
    )?);
    iw.add_document(&mut random, document3)?;
    iw.commit(&mut random)?;
    iw.force_merge(&mut random, 1)?;

    let reader = iw.get_reader(&mut random)?;
    let searcher = new_searcher(&mut random, reader)?;
    iw.close(&mut random)?;
    Ok(searcher)
  }
}

#[test]
fn test_euclidean_similarity_values_source() -> Result<()> {
  let ctx = &SEARCHER.get_leaf_contexts()?[0];
  let float_query_vector = [9.0, 1.0, -10.0];

  // Check the DVS score by passing the indexed and query vectors to compare.
  let mut dv = similarity_to_query_vector_f32(ctx, &float_query_vector, "knnFloatField1")?;
  assert!(
    dv.advance_exact(0)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean.compare_f32(&[1.0, 2.0, 3.0], &float_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(1)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean.compare_f32(&[1.0, 2.0, 3.0], &float_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(2)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean.compare_f32(&[1.0, 2.0, 3.0], &float_query_vector)?
        )
  );
  let mut dv = similarity_to_query_vector_f32(ctx, &float_query_vector, "knnFloatField5")?;
  assert!(
    dv.advance_exact(0)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean
            .compare_f32(&[-6.7, -1.0, -0.9], &float_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(1)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean
            .compare_f32(&[2.0, 13.2, 9.1], &float_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(2)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean.compare_f32(&[5.2, 3.2, 3.1], &float_query_vector)?
        )
  );
  let byte_query_vector = [-128, 2, 127].map(|v: i8| v as u8);
  let mut dv = similarity_to_query_vector_u8(ctx, &byte_query_vector, "knnByteField1")?;
  assert!(
    dv.advance_exact(0)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean.compare_u8(&[106, 80, 127], &byte_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(1)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean
            .compare_u8(&[1, -2, -30].map(|v: i8| v as u8), &byte_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(2)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean
            .compare_u8(&[-128, 0, 127].map(|v: i8| v as u8), &byte_query_vector)?
        )
  );
  let mut dv = similarity_to_query_vector_u8(ctx, &byte_query_vector, "knnByteField5")?;
  assert!(!dv.advance_exact(0)?);
  assert!(!dv.advance_exact(1)?);
  assert!(
    dv.advance_exact(2)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Euclidean
            .compare_u8(&[-120, -2, 3].map(|v: i8| v as u8), &byte_query_vector)?
        )
  );
  Ok(())
}

#[test]
fn test_dot_similarity_values_source() -> Result<()> {
  let ctx = &SEARCHER.get_leaf_contexts()?[0];
  let float_query_vector = [10.0, 1.0, -8.5];

  // Check the DVS score by passing the indexed and query vectors to compare.
  let mut dv = similarity_to_query_vector_f32(ctx, &float_query_vector, "knnFloatField2")?;
  assert!(
    dv.advance_exact(0)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::DotProduct
            .compare_f32(&[2.2, -3.2, -3.1], &float_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(1)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::DotProduct
            .compare_f32(&[-5.2, 8.7, 3.1], &float_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(2)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::DotProduct
            .compare_f32(&[-8.0, 7.0, -6.0], &float_query_vector)?
        )
  );
  let byte_query_vector = [-128, 2, 127].map(|v: i8| v as u8);
  let mut dv = similarity_to_query_vector_u8(ctx, &byte_query_vector, "knnByteField2")?;
  assert!(
    dv.advance_exact(0)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::DotProduct.compare_u8(&[4, 2, 3], &byte_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(1)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::DotProduct.compare_u8(&[40, 21, 3], &byte_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(2)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::DotProduct
            .compare_u8(&[-1, -2, -3].map(|v: i8| v as u8), &byte_query_vector)?
        )
  );
  Ok(())
}

#[test]
fn test_cosine_similarity_values_source() -> Result<()> {
  let ctx = &SEARCHER.get_leaf_contexts()?[0];
  let float_query_vector = [0.6, -1.6, 38.0];

  // Check the DVS score by passing the indexed and query vectors to compare.
  let mut dv = similarity_to_query_vector_f32(ctx, &float_query_vector, "knnFloatField3")?;
  assert!(
    dv.advance_exact(0)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Cosine.compare_f32(&[4.5, 10.3, -7.0], &float_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(1)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Cosine.compare_f32(&[0.2, -3.2, 3.1], &float_query_vector)?
        )
  );
  assert!(!dv.advance_exact(2)?);
  let byte_query_vector = [-10, 8, 0].map(|v: i8| v as u8);
  let mut dv = similarity_to_query_vector_u8(ctx, &byte_query_vector, "knnByteField3")?;
  assert!(
    dv.advance_exact(0)?
      && dv.double_value(None)?
        == f64::from(
          VectorSimilarityFunction::Cosine
            .compare_u8(&[-121, -64, -1].map(|v: i8| v as u8), &byte_query_vector)?
        )
  );
  assert!(
    dv.advance_exact(1)?
      && dv.double_value(None)?
        == f64::from(VectorSimilarityFunction::Cosine.compare_u8(&[9, 2, 3], &byte_query_vector)?)
  );
  assert!(
    dv.advance_exact(2)?
      && dv.double_value(None)?
        == f64::from(VectorSimilarityFunction::Cosine.compare_u8(&[4, 2, 3], &byte_query_vector)?)
  );
  Ok(())
}

#[test]
fn test_maximum_product_similarity_values_source() -> Result<()> {
  let ctx = &SEARCHER.get_leaf_contexts()?[0];
  let float_query_vector = [1.0, -6.0, -10.0];

  // Check the DVS score by passing the indexed and query vectors to compare.
  let mut dv = similarity_to_query_vector_f32(ctx, &float_query_vector, "knnFloatField4")?;
  assert!(dv.advance_exact(0)?);
  assert!(
    (f64::from(
      VectorSimilarityFunction::MaximumInnerProduct
        .compare_f32(&[-1.3, 1.0, 1.0], &float_query_vector)?
    ) - dv.double_value(None)?)
    .abs()
      <= 0.0001
  );
  assert!(!dv.advance_exact(1)?);
  assert!(!dv.advance_exact(2)?);
  let byte_query_vector = [-127, 127, 127].map(|v: i8| v as u8);
  let mut dv = similarity_to_query_vector_u8(ctx, &byte_query_vector, "knnByteField4")?;
  assert!(dv.advance_exact(0)?);
  assert!(
    (f64::from(
      VectorSimilarityFunction::MaximumInnerProduct
        .compare_u8(&[-127, 127, 127].map(|v: i8| v as u8), &byte_query_vector)?
    ) - dv.double_value(None)?)
    .abs()
      <= 0.0001
  );
  assert!(dv.advance_exact(1)?);
  assert!(
    (f64::from(
      VectorSimilarityFunction::MaximumInnerProduct
        .compare_u8(&[14, 29, 31], &byte_query_vector)?
    ) - dv.double_value(None)?)
    .abs()
      <= 0.0001
  );
  assert!(dv.advance_exact(2)?);
  assert!(
    (f64::from(
      VectorSimilarityFunction::MaximumInnerProduct
        .compare_u8(&[-4, -2, -128].map(|v: i8| v as u8), &byte_query_vector)?
    ) - dv.double_value(None)?)
    .abs()
      <= 0.0001
  );
  Ok(())
}

#[test]
fn test_failures_with_similarity_values_source() -> Result<()> {
  let ctx = &SEARCHER.get_leaf_contexts()?[0];
  let float_query_vector = [1.1, 2.2, 3.3];
  let byte_query_vector = [-10, 20, 30].map(|v: i8| v as u8);
  assert!(
    matches!(similarity_to_query_vector_f32(ctx, &float_query_vector, "knnByteField1"), Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)))
  );
  assert!(
    matches!(similarity_to_query_vector_u8(ctx, &byte_query_vector, "knnFloatField1"), Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)))
  );
  let mut dv = similarity_to_query_vector_f32(ctx, &float_query_vector, "knnFloatField1")?;
  assert!(dv.advance_exact(0)?);
  assert_eq!(
    dv.double_value(None)?,
    f64::from(
      VectorSimilarityFunction::Euclidean.compare_f32(&[1.0, 2.0, 3.0], &float_query_vector)?
    )
  );
  assert_ne!(
    dv.double_value(None)?,
    f64::from(
      VectorSimilarityFunction::DotProduct.compare_f32(&[1.0, 2.0, 3.0], &float_query_vector)?
    )
  );
  assert_ne!(
    dv.double_value(None)?,
    f64::from(VectorSimilarityFunction::Cosine.compare_f32(&[1.0, 2.0, 3.0], &float_query_vector)?)
  );
  assert_ne!(
    dv.double_value(None)?,
    f64::from(
      VectorSimilarityFunction::MaximumInnerProduct
        .compare_f32(&[1.0, 2.0, 3.0], &float_query_vector)?
    )
  );
  Ok(())
}
