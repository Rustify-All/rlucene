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
use std::collections::HashMap;

use crate::core::index::doc_values_skip_index_type::DocValuesSkipIndexType;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;

/// Experimental description of the indexing and storage options for a field.
pub trait IndexableFieldType {
  /// Returns true if the field's value should be stored.
  fn stored(&self) -> bool;

  /// Returns whether inversion uses tokenization. A field can supply its own
  /// stream or use an analyzer. With [`IndexOptions::None`] there are no postings
  /// to invert, so this setting has no effect on token production.
  fn tokenized(&self) -> bool;

  /// Returns whether to store a per-document term dictionary for this field.
  /// This provides document-oriented access to the indexed terms. Term vectors
  /// require postings and are invalid with [`IndexOptions::None`].
  fn store_term_vectors(&self) -> bool;

  /// Returns whether term vectors include token start and end offsets. Requires
  /// [`Self::store_term_vectors`].
  fn store_term_vector_offsets(&self) -> bool;

  /// Returns whether term vectors include token positions. Requires
  /// [`Self::store_term_vectors`].
  fn store_term_vector_positions(&self) -> bool;

  /// Returns whether token payloads are stored in the term vectors.
  /// This requires both [`Self::store_term_vectors`] and
  /// [`Self::store_term_vector_positions`] to be enabled.
  fn store_term_vector_payloads(&self) -> bool;

  /// Returns whether to omit per-document norms. This saves space but prevents
  /// scoring from using information encoded in the norm, such as field length.
  fn omit_norms(&self) -> bool;

  /// Returns the level of detail to record in postings.
  fn index_options(&self) -> &IndexOptions;

  /// Returns the representation used for per-document values, or
  /// [`DocValuesType::None`] if the field has no doc values.
  fn doc_values_type(&self) -> &DocValuesType;

  /// Returns the skip index type for doc values, including the option to omit it.
  fn doc_values_skip_index_type(&self) -> &DocValuesSkipIndexType;

  /// Returns the total number of data dimensions per point, or zero if this field
  /// does not index points.
  fn point_dimension_count(&self) -> usize;

  /// Returns the number of leading point dimensions used to partition the index.
  fn point_index_dimension_count(&self) -> usize;

  /// Returns the encoded width in bytes of each point dimension.
  fn point_num_bytes(&self) -> usize;

  /// Returns the number of components per vector, or zero for a non-vector field.
  fn vector_dimension(&self) -> i32;

  /// Returns the encoding of the vector components.
  fn vector_encoding(&self) -> &VectorEncoding;

  /// Returns the similarity function used to compare vectors for this field.
  fn vector_similarity_function(&self) -> &VectorSimilarityFunction;

  /// Borrows the field type's attributes when present. Configure them before
  /// sharing the field type with indexing threads. An implementation may
  /// return `None` when it has no attributes.
  fn get_attributes(&self) -> Option<&HashMap<String, String>>;
}

impl<T> IndexableFieldType for &T
where
  T: IndexableFieldType,
{
  fn stored(&self) -> bool {
    (**self).stored()
  }

  fn tokenized(&self) -> bool {
    (**self).tokenized()
  }

  fn store_term_vectors(&self) -> bool {
    (**self).store_term_vectors()
  }

  fn store_term_vector_offsets(&self) -> bool {
    (**self).store_term_vector_offsets()
  }

  fn store_term_vector_positions(&self) -> bool {
    (**self).store_term_vector_positions()
  }

  fn store_term_vector_payloads(&self) -> bool {
    (**self).store_term_vector_payloads()
  }

  fn omit_norms(&self) -> bool {
    (**self).omit_norms()
  }

  fn index_options(&self) -> &IndexOptions {
    (**self).index_options()
  }

  fn doc_values_type(&self) -> &DocValuesType {
    (**self).doc_values_type()
  }

  fn doc_values_skip_index_type(&self) -> &DocValuesSkipIndexType {
    (**self).doc_values_skip_index_type()
  }

  fn point_dimension_count(&self) -> usize {
    (**self).point_dimension_count()
  }

  fn point_index_dimension_count(&self) -> usize {
    (**self).point_index_dimension_count()
  }

  fn point_num_bytes(&self) -> usize {
    (**self).point_num_bytes()
  }

  fn vector_dimension(&self) -> i32 {
    (**self).vector_dimension()
  }

  fn vector_encoding(&self) -> &VectorEncoding {
    (**self).vector_encoding()
  }

  fn vector_similarity_function(&self) -> &VectorSimilarityFunction {
    (**self).vector_similarity_function()
  }

  fn get_attributes(&self) -> Option<&HashMap<String, String>> {
    (**self).get_attributes()
  }
}

pub enum IndexableFieldTypeEnum<'a> {
  FieldType(&'a crate::core::document::field_type::FieldType),
  Custom(&'a dyn IndexableFieldType),
}

impl<'a> From<&'a crate::core::document::field_type::FieldType> for IndexableFieldTypeEnum<'a> {
  fn from(field_type: &'a crate::core::document::field_type::FieldType) -> Self {
    Self::FieldType(field_type)
  }
}

impl IndexableFieldType for IndexableFieldTypeEnum<'_> {
  fn stored(&self) -> bool {
    match self {
      Self::FieldType(field_type) => field_type.stored(),
      Self::Custom(field_type) => field_type.stored(),
    }
  }

  fn tokenized(&self) -> bool {
    match self {
      Self::FieldType(field_type) => field_type.tokenized(),
      Self::Custom(field_type) => field_type.tokenized(),
    }
  }

  fn store_term_vectors(&self) -> bool {
    match self {
      Self::FieldType(field_type) => field_type.store_term_vectors(),
      Self::Custom(field_type) => field_type.store_term_vectors(),
    }
  }

  fn store_term_vector_offsets(&self) -> bool {
    match self {
      Self::FieldType(field_type) => field_type.store_term_vector_offsets(),
      Self::Custom(field_type) => field_type.store_term_vector_offsets(),
    }
  }

  fn store_term_vector_positions(&self) -> bool {
    match self {
      Self::FieldType(field_type) => field_type.store_term_vector_positions(),
      Self::Custom(field_type) => field_type.store_term_vector_positions(),
    }
  }

  fn store_term_vector_payloads(&self) -> bool {
    match self {
      Self::FieldType(field_type) => field_type.store_term_vector_payloads(),
      Self::Custom(field_type) => field_type.store_term_vector_payloads(),
    }
  }

  fn omit_norms(&self) -> bool {
    match self {
      Self::FieldType(field_type) => field_type.omit_norms(),
      Self::Custom(field_type) => field_type.omit_norms(),
    }
  }

  fn index_options(&self) -> &IndexOptions {
    match self {
      Self::FieldType(field_type) => field_type.index_options(),
      Self::Custom(field_type) => field_type.index_options(),
    }
  }

  fn doc_values_type(&self) -> &DocValuesType {
    match self {
      Self::FieldType(field_type) => field_type.doc_values_type(),
      Self::Custom(field_type) => field_type.doc_values_type(),
    }
  }

  fn doc_values_skip_index_type(&self) -> &DocValuesSkipIndexType {
    match self {
      Self::FieldType(field_type) => field_type.doc_values_skip_index_type(),
      Self::Custom(field_type) => field_type.doc_values_skip_index_type(),
    }
  }

  fn point_dimension_count(&self) -> usize {
    match self {
      Self::FieldType(field_type) => field_type.point_dimension_count(),
      Self::Custom(field_type) => field_type.point_dimension_count(),
    }
  }

  fn point_index_dimension_count(&self) -> usize {
    match self {
      Self::FieldType(field_type) => field_type.point_index_dimension_count(),
      Self::Custom(field_type) => field_type.point_index_dimension_count(),
    }
  }

  fn point_num_bytes(&self) -> usize {
    match self {
      Self::FieldType(field_type) => field_type.point_num_bytes(),
      Self::Custom(field_type) => field_type.point_num_bytes(),
    }
  }

  fn vector_dimension(&self) -> i32 {
    match self {
      Self::FieldType(field_type) => field_type.vector_dimension(),
      Self::Custom(field_type) => field_type.vector_dimension(),
    }
  }

  fn vector_encoding(&self) -> &VectorEncoding {
    match self {
      Self::FieldType(field_type) => field_type.vector_encoding(),
      Self::Custom(field_type) => field_type.vector_encoding(),
    }
  }

  fn vector_similarity_function(&self) -> &VectorSimilarityFunction {
    match self {
      Self::FieldType(field_type) => field_type.vector_similarity_function(),
      Self::Custom(field_type) => field_type.vector_similarity_function(),
    }
  }

  fn get_attributes(&self) -> Option<&HashMap<String, String>> {
    match self {
      Self::FieldType(field_type) => field_type.get_attributes(),
      Self::Custom(field_type) => field_type.get_attributes(),
    }
  }
}
