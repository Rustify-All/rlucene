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
use crate::core::index::BytesRef;
use crate::core::index::dummy::dummy_doc_index_iterator::DummyDocIndexIterator;
use crate::core::index::float_vector_values::FloatVectorValues;
use crate::core::index::knn_vector_values::{BitsImpl, KnnVectorValues};
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::search::dummy::dummy_vector_scorer::DummyVectorScorer;
use crate::core::util::bits::Bits;
use crate::core::util::byte_block_pool::ByteBlockPool;
use crate::core::util::bytes_ref_hash::{BytesRefHash, DirectBytesStartArray};
use crate::core::util::clone::TryClone;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::term_and_vector::TermAndVector;
use std::sync::Arc;

/// Stores terms and L2-normalized vectors in model order. The term dictionary maps byte sequences
/// to ordinals, and each ordinal identifies the same row for both term and vector lookups.
///
/// Populate the model before sharing it with scorers. Copies share the dictionary and its backing
/// storage.
#[derive(Clone)]
pub struct Word2VecModel {
  dictionary_size: usize,
  vector_dimension: usize,
  dictionary: Arc<Dictionary>,
}

// A scorer's copy shares the immutable rows, hash table and backing pool.
struct Dictionary {
  terms_and_vectors: Vec<TermAndVector>,
  word2vec: BytesRefHash<DirectBytesStartArray>,
  pool: ByteBlockPool,
}

impl Word2VecModel {
  /// Reserves space for `dictionary_size` rows. The declared size and dimension are reported to
  /// vector consumers, including while the model is being loaded.
  pub fn new(dictionary_size: usize, vector_dimension: usize) -> Result<Self> {
    let mut terms_and_vectors = Vec::new();
    terms_and_vectors
      .try_reserve_exact(dictionary_size)
      .map_err(|e| LuceneError::illegal_argument(e.to_string()))?;
    Ok(Self {
      dictionary_size,
      vector_dimension,
      dictionary: Arc::new(Dictionary {
        terms_and_vectors,
        word2vec: BytesRefHash::new()?,
        pool: ByteBlockPool::default(),
      }),
    })
  }

  /// Normalizes and appends a row. The dictionary must be uniquely owned and have room within the
  /// declared size. The caller supplies vectors of the declared dimension.
  pub fn add_term_and_vector(&mut self, model_entry: TermAndVector) -> Result<()> {
    let model_entry = model_entry.normalize_vector()?;
    let dictionary = Arc::get_mut(&mut self.dictionary)
      .ok_or_else(|| LuceneError::illegal_state("model is already shared by a scorer"))?;
    if dictionary.terms_and_vectors.len() >= self.dictionary_size {
      return Err(LuceneError::array_index_out_of_bounds(
        "more terms than the declared dictionary size",
      ));
    }
    // The term hash and row vector assign ordinals in insertion order. Model terms must be unique
    // for the ordinals to stay aligned.
    let entry = dictionary.terms_and_vectors.push_mut(model_entry);
    dictionary.word2vec.add(&entry.term, &mut dictionary.pool)?;
    Ok(())
  }

  /// Borrows the normalized vector for the exact term bytes, or returns `None` if the term is
  /// absent.
  pub fn vector_value_by_term(&self, term: &BytesRef<Vec<u8>>) -> Result<Option<&[f32]>> {
    let term_ord = self.dictionary.word2vec.find(term, &self.dictionary.pool)?;
    if term_ord < 0 {
      return Ok(None);
    }
    Ok(
      self
        .dictionary
        .terms_and_vectors
        .get(term_ord as usize)
        .map(|v| v.vector.as_slice()),
    )
  }

  /// Borrows the term at a model ordinal. Returns an error for an ordinal without a loaded row.
  pub fn term_value(&self, target_ord: usize) -> Result<&BytesRef<Vec<u8>>> {
    self
      .dictionary
      .terms_and_vectors
      .get(target_ord)
      .map(|v| &v.term)
      .ok_or_else(|| {
        LuceneError::array_index_out_of_bounds(format!("unknown term ordinal: {target_ord}"))
      })
  }
}

impl KnnVectorValues for Word2VecModel {
  fn dimension(&self) -> usize {
    self.vector_dimension
  }

  fn size(&self) -> usize {
    self.dictionary_size
  }

  type KnnVectorValues = Self;

  fn copy(&self) -> Result<Self> {
    Ok(self.clone())
  }

  fn get_encoding(&self) -> VectorEncoding {
    FloatVectorValues::get_encoding(self)
  }

  type Bits<'a, B>
    = BitsImpl<B, &'a Self>
  where
    B: Bits,
    Self: 'a;
  fn get_accept_ords<'a, B: Bits>(&'a self, accept_docs: Option<B>) -> Option<Self::Bits<'a, B>> {
    self.default_get_accept_ords(accept_docs)
  }

  type DocIndexIterator = DummyDocIndexIterator;
}

impl FloatVectorValues for Word2VecModel {
  type VectorValue<'v>
    = &'v [f32]
  where
    Self: 'v;
  fn vector_value(&self, target_ord: usize) -> Result<Self::VectorValue<'_>> {
    self
      .dictionary
      .terms_and_vectors
      .get(target_ord)
      .map(|v| v.vector.as_slice())
      .ok_or_else(|| {
        LuceneError::array_index_out_of_bounds(format!("unknown vector ordinal: {target_ord}"))
      })
  }

  type FloatVectorValues = Self;

  fn float_copy(&self) -> Result<Option<Self>> {
    self.copy().map(Some)
  }

  type VectorScorer = DummyVectorScorer;
}

impl TryClone for Word2VecModel {
  fn try_clone(&self) -> Result<Self> {
    self.copy()
  }
}
