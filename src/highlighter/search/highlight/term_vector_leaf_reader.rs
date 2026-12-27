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
use crate::core::codecs::dummy::dummy_binary_doc_values::DummyBinaryDocValues;
use crate::core::codecs::dummy::dummy_doc_values_skipper::DummyDocValuesSkipper;
use crate::core::codecs::dummy::dummy_numeric_doc_values::DummyNumericDocValues;
use crate::core::codecs::dummy::dummy_sorted_doc_values::DummySortedDocValues;
use crate::core::codecs::dummy::dummy_sorted_numeric_doc_values::DummySortedNumericDocValues;
use crate::core::codecs::dummy::dummy_sorted_set_doc_values::DummySortedSetDocValues;
use crate::core::index::dummy::dummy_byte_vector_values::DummyByteVectorValues;
use crate::core::index::dummy::dummy_cache_helper::DummyCacheHelper;
use crate::core::index::dummy::dummy_float_vector_values::DummyFloatVectorValues;
use crate::core::index::dummy::dummy_point_value_base::DummyPointValues;
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::index_reader::{IndexReader, IndexReaderBase, LeafReaderContextKind};
use crate::core::index::leaf_metadata::LeafMetaData;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::term::Term;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::util::bits::Bits;
use crate::core::util::dummy::dummy_bits::DummyBits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{Display, Formatter};
use std::sync::{Arc, LazyLock};

use crate::core::codecs::stored_fields_writer::StoredFieldsWriter;
use crate::core::codecs::term_vectors_reader::DefaultTermVectorsReader;
use crate::core::index::doc_values_skip_index_type::DocValuesSkipIndexType;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::field_info::{EMPTY_FIELD_ATTRIBUTES, FieldInfo};
use crate::core::index::fields::Fields;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::stored_field_visitor::StoredFieldVisitor;
use crate::core::index::stored_fields::{RawStoredFieldsReader, StoredFields};
use crate::core::index::term_vectors::{RawTermVectors, TermVectors};
use crate::core::index::terms::Terms;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::store::dummy::dummy_index_input::DummyIndexInput;
use crate::core::util::iterator::{VecIter, VecIteratorExt};
use crate::core::util::version::LATEST;

/// Wraps terms, typically from term vectors, in a single-document leaf reader.
///
/// Experimental.
pub struct TermVectorLeafReader<T> {
  base: IndexReaderBase,
  fields: Arc<TermVectorFields<T>>,
  field_infos: Arc<FieldInfos>,
}

impl<T: Terms> TermVectorLeafReader<T> {
  pub fn new(field: &str, terms: T) -> Result<Self> {
    Self::from_shared_terms(field, Arc::new(terms))
  }

  pub(super) fn from_shared_terms(field: &str, terms: Arc<T>) -> Result<Self> {
    let fields = Arc::new(TermVectorFields {
      names: vec![field.to_owned()],
      terms,
    });
    let terms = &fields.terms;

    let index_options = if !terms.has_freqs() {
      IndexOptions::Docs
    } else if !terms.has_positions() {
      IndexOptions::DocsAndFreqs
    } else if !terms.has_offsets() {
      IndexOptions::DocsAndFreqsAndPositions
    } else {
      IndexOptions::DocsAndFreqsAndPositionsAndOffsets
    };
    let field_info = FieldInfo::new(
      field,
      0,
      true,
      true,
      terms.has_payloads(),
      index_options,
      DocValuesType::None,
      DocValuesSkipIndexType::None,
      -1,
      EMPTY_FIELD_ATTRIBUTES.clone(),
      0,
      0,
      0,
      0,
      VectorEncoding::FLOAT32(4),
      VectorSimilarityFunction::Euclidean,
      false,
      false,
    )?;
    let field_infos = Arc::new(FieldInfos::new(vec![Arc::new(field_info)])?);
    Ok(Self {
      base: IndexReaderBase::new(),
      fields,
      field_infos,
    })
  }
}

/// The single field exposed by both the leaf and its term vectors.
pub struct TermVectorFields<T> {
  names: Vec<String>,
  terms: Arc<T>,
}

impl<T: Terms> Fields for TermVectorFields<T> {
  type FieldIter<'a>
    = VecIter<'a, String>
  where
    Self: 'a;

  fn iterator(&self) -> Result<Self::FieldIter<'_>> {
    Ok(self.names.iter_ext())
  }

  type Terms = Arc<T>;
  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    if self.names[0] != field {
      return Ok(None);
    }
    Ok(Some(self.terms.clone()))
  }

  fn size(&self) -> Result<i32> {
    Ok(1)
  }
}

impl<T> Display for TermVectorLeafReader<T> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    f.write_str("TermVectorLeafReader")
  }
}

impl<T: Terms> LeafReader for TermVectorLeafReader<T> {
  type Terms = Arc<T>;
  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    self.fields.terms(field)
  }

  type NumericDocValues = DummyNumericDocValues;
  fn get_numeric_doc_values(&self, _field: &str) -> Result<Option<Self::NumericDocValues>> {
    Ok(None)
  }

  type BinaryDocValues = DummyBinaryDocValues;
  fn get_binary_doc_values(&self, _field: &str) -> Result<Option<Self::BinaryDocValues>> {
    Ok(None)
  }

  type SortedDocValues = DummySortedDocValues;
  fn get_sorted_doc_values(&self, _field: &str) -> Result<Option<Self::SortedDocValues>> {
    Ok(None)
  }

  type SortedNumericDocValues = DummySortedNumericDocValues;
  fn get_sorted_numeric_doc_values(
    &self,
    _field: &str,
  ) -> Result<Option<Self::SortedNumericDocValues>> {
    Ok(None)
  }

  type SortedSetDocValues = DummySortedSetDocValues;
  fn get_sorted_set_doc_values(&self, _field: &str) -> Result<Option<Self::SortedSetDocValues>> {
    Ok(None)
  }

  type DocValuesSkipper = DummyDocValuesSkipper;
  fn get_doc_values_skipper(&self, _field: &str) -> Result<Option<Self::DocValuesSkipper>> {
    Ok(None)
  }

  type NormNumericDocValues = DummyNumericDocValues;
  fn get_norm_values(&self, _field: &str) -> Result<Option<Self::NormNumericDocValues>> {
    Ok(None) // Is this needed? See MemoryIndex for a way to do it.
  }

  fn get_field_infos(&self) -> Result<Arc<FieldInfos>> {
    Ok(self.field_infos.clone())
  }

  type Bits = DummyBits;
  fn get_live_docs(&self) -> Result<Option<Self::Bits>> {
    Ok(None)
  }

  type PointValues = DummyPointValues;
  fn get_point_values(&self, _field: &str) -> Result<Option<Self::PointValues>> {
    Ok(None)
  }

  type FloatVectorValues = DummyFloatVectorValues;
  fn get_float_vector_values(&self, _field: &str) -> Result<Option<Self::FloatVectorValues>> {
    Ok(None)
  }

  type ByteVectorValues = DummyByteVectorValues;
  fn get_byte_vector_values(&self, _field: &str) -> Result<Option<Self::ByteVectorValues>> {
    Ok(None)
  }

  fn search_nearest_vectors_f32<B, K, TV>(
    &self,
    _field: &str,
    _target: TV,
    _knn_collector: &mut K,
    _accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<f32>>,
  {
    Ok(())
  }
  fn search_nearest_vectors_u8<B, K, TV>(
    &self,
    _field: &str,
    _target: TV,
    _knn_collector: &mut K,
    _accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<u8>>,
  {
    Ok(())
  }
  fn check_integrity(&self) -> Result<()> {
    // No-op.
    Ok(())
  }

  fn get_metadata(&self) -> Result<&LeafMetaData> {
    // Java constructs metadata here, so a missing minimum version fails on
    // this call, not while opening the reader.
    static METADATA: LazyLock<Result<LeafMetaData>> =
      LazyLock::new(|| LeafMetaData::new(LATEST.major, None, None, false));
    METADATA.as_ref().map_err(Clone::clone)
  }

  type CacheHelper = DummyCacheHelper;
  fn get_core_cache_helper(&self) -> Result<Option<Self::CacheHelper>> {
    Ok(None)
  }
}

impl<T: Terms> IndexReader for TermVectorLeafReader<T> {
  type ContextKind = LeafReaderContextKind;
  fn do_close(&self) -> Result<()> {
    Ok(())
  }

  type TermVectors = Arc<TermVectorFields<T>>;
  fn term_vectors(&self) -> Result<Self::TermVectors> {
    Ok(self.fields.clone())
  }
  fn num_docs(&self) -> Result<i32> {
    Ok(1)
  }
  fn max_doc(&self) -> Result<i32> {
    Ok(1)
  }
  type StoredFields = TermVectorStoredFields;
  fn stored_fields(&self) -> Result<Self::StoredFields> {
    Ok(TermVectorStoredFields)
  }
  type ReaderCacheHelper = DummyCacheHelper;
  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    Ok(None)
  }
  fn doc_freq(&self, term: &Term) -> Result<i32> {
    LeafReader::doc_freq(self, term)
  }
  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    LeafReader::get_total_term_freq(self, term)
  }
  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    LeafReader::get_sum_doc_freq(self, field)
  }
  fn get_doc_count(&self, field: &str) -> Result<i32> {
    LeafReader::get_doc_count(self, field)
  }
  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    LeafReader::get_sum_total_term_freq(self, field)
  }
  fn index_base(&self) -> &IndexReaderBase {
    &self.base
  }
}

impl<T> RawTermVectors for Arc<TermVectorFields<T>> {
  type IndexInput = DummyIndexInput;
  fn raw_term_vectors_mut(&mut self) -> Result<&mut DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available",
    ))
  }
  fn raw_term_vectors(&self) -> Result<&DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available",
    ))
  }
}

impl<T: Terms> TermVectors for Arc<TermVectorFields<T>> {
  type Fields = Self;
  type Terms = Arc<T>;
  fn get(&mut self, doc: i32) -> Result<Option<Self>> {
    Ok((doc == 0).then(|| self.clone()))
  }
  fn get_field_terms(&mut self, doc: i32, field: &str) -> Result<Option<Arc<T>>> {
    self.default_get_field_terms(doc, field)
  }
}

/// This reader has no stored fields.
pub struct TermVectorStoredFields;

impl RawStoredFieldsReader for TermVectorStoredFields {
  type IndexInput = DummyIndexInput;
}

impl StoredFields for TermVectorStoredFields {
  fn document_with_visitor<S: StoredFieldsWriter, V: StoredFieldVisitor>(
    &mut self,
    _doc_id: i32,
    _visitor: &mut V,
    _writer: Option<&mut S>,
  ) -> Result<()> {
    Ok(())
  }
}
