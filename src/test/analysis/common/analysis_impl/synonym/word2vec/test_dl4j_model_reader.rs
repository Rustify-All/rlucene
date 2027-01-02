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
use crate::analysis::common::analysis_impl::synonym::word2vec::dl4j_model_reader::{
  Dl4jModelReader, decode_b64_term,
};
use crate::core::index::{BytesRef, knn_vector_values::KnnVectorValues};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[allow(dead_code)] // for quick search
struct TestDl4jModelReader;

const MODEL_FILE: &str = "word2vec-model.zip";
const MODEL_EMPTY_FILE: &str = "word2vec-empty-model.zip";
const CORRUPTED_VECTOR_DIMENSION_MODEL_FILE: &str = "word2vec-corrupted-vector-dimension-model.zip";

fn get_resource_as_stream(name: &str) -> Result<impl Read> {
  Ok(File::open(
    Path::new(file!())
      .parent()
      .expect("test resource directory")
      .join(name),
  )?)
}

// The first header value declares the dictionary size. This assertion checks model metadata.
#[test]
fn read_zip_file_with_metadata_should_return_dictionary_size() -> Result<()> {
  let mut unit = Dl4jModelReader::new(get_resource_as_stream(MODEL_FILE)?);
  let model = unit.read()?;
  let expected_dictionary_size = 235;
  assert_eq!(expected_dictionary_size, model.size());
  Ok(())
}

// The second header value gives the number of components per vector.
#[test]
fn read_zip_file_with_metadata_should_return_vector_length() -> Result<()> {
  let mut unit = Dl4jModelReader::new(get_resource_as_stream(MODEL_FILE)?);
  let model = unit.read()?;
  let expected_vector_dimension = 100;
  assert_eq!(expected_vector_dimension, model.dimension());
  Ok(())
}

// Reading the first row to detect Base64 encoding must still leave its decoded term at ordinal
// zero.
#[test]
fn read_zip_file_should_return_decoded_term() -> Result<()> {
  let mut unit = Dl4jModelReader::new(get_resource_as_stream(MODEL_FILE)?);
  let model = unit.read()?;
  let expected_decoded_first_term = BytesRef::from_string("it");
  assert_eq!(&expected_decoded_first_term, model.term_value(0)?);
  Ok(())
}

// Check the DL4J prefix and term decoding independently of ZIP processing.
#[test]
fn decode_term_encoded_term_should_return_decoded_term() -> Result<()> {
  let _unit = Dl4jModelReader::new(get_resource_as_stream(MODEL_FILE)?);
  let original_input = "lucene".as_bytes();
  let b64_encoded_lucene_term = STANDARD.encode(original_input);
  let word2vec_encoded_lucene_term = format!("B64:{b64_encoded_lucene_term}");
  assert_eq!(
    BytesRef::from_string("lucene"),
    decode_b64_term(&word2vec_encoded_lucene_term)?
  );
  Ok(())
}

// Without a syn0 entry there is no model to load. The reader reports an invalid argument.
#[test]
fn read_empty_zip_file_should_throw_exception() -> Result<()> {
  let _unit = Dl4jModelReader::new(get_resource_as_stream(MODEL_FILE)?);
  let stream = get_resource_as_stream(MODEL_EMPTY_FILE)?;
  let mut unit = Dl4jModelReader::new(stream);
  let err = unit.read().err().expect("missing syn0");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}

// A vector whose component count disagrees with the header makes the model inconsistent.
#[test]
fn read_corrupted_vector_dimension_model_file_should_throw_exception() -> Result<()> {
  let _unit = Dl4jModelReader::new(get_resource_as_stream(MODEL_FILE)?);
  let stream = get_resource_as_stream(CORRUPTED_VECTOR_DIMENSION_MODEL_FILE)?;
  let mut unit = Dl4jModelReader::new(stream);
  let err = unit.read().err().expect("wrong dimension");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalState(_)));
  Ok(())
}
