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
use std::fmt::{self, Write};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::core::index::doc_values_skip_index_type::DocValuesSkipIndexType;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::indexable_field_type::IndexableFieldType;
use crate::core::index::point_values::{MAX_DIMENSIONS, MAX_INDEX_DIMENSIONS, MAX_NUM_BYTES};
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Describes the properties of a field.
#[derive(Clone, Debug)]
pub struct FieldType {
  stored: bool,
  tokenized: bool,
  store_term_vectors: bool,
  store_term_vector_offsets: bool,
  store_term_vector_positions: bool,
  store_term_vector_payloads: bool,
  omit_norms: bool,
  index_options: IndexOptions,
  frozen: bool,
  doc_values_type: DocValuesType,
  doc_values_skip_index: DocValuesSkipIndexType,
  point_dimensions: PointDimensions,
  vectors: Option<Arc<VectorOptions>>,
  // Most fields have no attributes. Share populated maps until a clone is changed.
  attributes: Option<Arc<HashMap<String, String>>>,
}

#[derive(Clone, Debug, Default)]
struct PointDimensions {
  inline: [u8; 3],
  wide: Option<Arc<[usize; 3]>>,
}

#[derive(Clone, Debug)]
struct VectorOptions {
  dimension: i32,
  encoding: VectorEncoding,
  similarity: VectorSimilarityFunction,
}

const DEFAULT_VECTORS: VectorOptions = VectorOptions {
  dimension: 0,
  encoding: VectorEncoding::FLOAT32(4),
  similarity: VectorSimilarityFunction::Euclidean,
};

impl Default for FieldType {
  fn default() -> Self {
    Self::new()
  }
}

impl FieldType {
  fn vectors(&self) -> &VectorOptions {
    self.vectors.as_deref().unwrap_or(&DEFAULT_VECTORS)
  }

  /// Creates a new FieldType with default properties.
  pub fn new() -> Self {
    Self {
      stored: false,
      tokenized: true,
      store_term_vectors: false,
      store_term_vector_offsets: false,
      store_term_vector_positions: false,
      store_term_vector_payloads: false,
      omit_norms: false,
      index_options: IndexOptions::None,
      frozen: false,
      doc_values_type: DocValuesType::None,
      doc_values_skip_index: DocValuesSkipIndexType::None,
      point_dimensions: PointDimensions::default(),
      vectors: None,
      attributes: None,
    }
  }

  /// Copies the indexing and storage settings and any codec attributes into
  /// a mutable field type. Unlike `clone`, this clears the frozen flag.
  pub fn from_ref<FT>(ref_field: &FT) -> Result<Self>
  where
    FT: IndexableFieldType,
  {
    Ok(Self {
      stored: ref_field.stored(),
      tokenized: ref_field.tokenized(),
      store_term_vectors: ref_field.store_term_vectors(),
      store_term_vector_offsets: ref_field.store_term_vector_offsets(),
      store_term_vector_positions: ref_field.store_term_vector_positions(),
      store_term_vector_payloads: ref_field.store_term_vector_payloads(),
      omit_norms: ref_field.omit_norms(),
      index_options: *ref_field.index_options(),
      // A copy must remain editable even if its source was frozen.
      frozen: false,
      doc_values_type: *ref_field.doc_values_type(),
      doc_values_skip_index: *ref_field.doc_values_skip_index_type(),
      point_dimensions: {
        let dimensions = [
          ref_field.point_dimension_count(),
          ref_field.point_index_dimension_count(),
          ref_field.point_num_bytes(),
        ];
        match dimensions.map(u8::try_from) {
          [Ok(count), Ok(index_count), Ok(bytes)] => PointDimensions {
            inline: [count, index_count, bytes],
            wide: None,
          },
          _ => PointDimensions {
            inline: [0; 3],
            wide: Some(Arc::new(dimensions)),
          },
        }
      },
      vectors: {
        let dimension = ref_field.vector_dimension();
        let encoding = *ref_field.vector_encoding();
        let similarity = *ref_field.vector_similarity_function();
        if dimension == 0
          && matches!(encoding, VectorEncoding::FLOAT32(4))
          && similarity == VectorSimilarityFunction::Euclidean
        {
          None
        } else {
          Some(Arc::new(VectorOptions {
            dimension,
            encoding,
            similarity,
          }))
        }
      },
      attributes: ref_field.get_attributes().cloned().map(Arc::new),
    })
  }
  /// Returns an error if this field type is frozen. Setters check this before making changes.
  pub fn check_if_frozen(&self) -> Result<()> {
    if self.frozen {
      return Err(LuceneError::illegal_state(
        "this FieldType is already frozen and cannot be changed",
      ));
    }
    Ok(())
  }
  /// Prevents future changes.
  /// It is recommended that this is called once the FieldType's properties
  /// have been set, to prevent unintentional state changes.
  pub fn freeze(&mut self) {
    self.frozen = true;
  }

  /// Set to true to store this field.
  ///
  /// # Error
  ///
  /// Error if this FieldType is frozen against future modifications.
  pub fn set_stored(&mut self, value: bool) -> Result<()> {
    self.check_if_frozen()?;
    self.stored = value;
    Ok(())
  }

  /// Enables tokenization for postings. A field that supplies its own token
  /// stream bypasses the analyzer. Returns an error if the type is frozen.
  pub fn set_tokenized(&mut self, value: bool) -> Result<()> {
    self.check_if_frozen()?;
    self.tokenized = value;
    Ok(())
  }

  /// Set to true if this field should store term vectors.
  ///
  /// # Error
  ///
  /// Error if this FieldType is frozen against future modifications.
  pub fn set_store_term_vectors(&mut self, value: bool) -> Result<()> {
    self.check_if_frozen()?;
    self.store_term_vectors = value;
    Ok(())
  }
  /// Set to true to also store token character offsets into the term vector
  /// for this field.
  ///
  /// # Error
  ///
  /// Error if this FieldType is frozen against future modifications.
  pub fn set_store_term_vector_offsets(&mut self, value: bool) -> Result<()> {
    self.check_if_frozen()?;
    self.store_term_vector_offsets = value;
    Ok(())
  }

  /// Set to true to also store token positions into the term vector for this
  /// field.
  ///
  /// # Error
  ///
  /// Error if this FieldType is frozen against future modifications.
  pub fn set_store_term_vector_positions(&mut self, value: bool) -> Result<()> {
    self.check_if_frozen()?;
    self.store_term_vector_positions = value;
    Ok(())
  }
  /// Set to true to also store token payloads into the term vector for this
  /// field.
  ///
  /// # Error
  ///
  /// Error if this FieldType is frozen against future modifications.
  pub fn set_store_term_vector_payloads(&mut self, value: bool) -> Result<()> {
    self.check_if_frozen()?;
    self.store_term_vector_payloads = value;
    Ok(())
  }
  /// Set to true to omit normalization values for the field.
  ///
  /// # Error
  ///
  /// Error if this FieldType is frozen against future modifications.
  pub fn set_omit_norms(&mut self, value: bool) -> Result<()> {
    self.check_if_frozen()?;
    self.omit_norms = value;
    Ok(())
  }
  /// Sets the information to record in postings. Returns an error if the type is frozen.
  pub fn set_index_options(&mut self, value: IndexOptions) -> Result<()> {
    self.check_if_frozen()?;
    self.index_options = value;
    Ok(())
  }

  /// Indexes all point dimensions. Pass zero for both arguments to disable
  /// points. The same limits apply as in [`Self::set_dimensions_with_index`].
  pub fn set_dimensions(
    &mut self,
    dimension_count: usize,
    dimension_num_bytes: usize,
  ) -> Result<()> {
    self.set_dimensions_with_index(dimension_count, dimension_count, dimension_num_bytes)
  }

  /// Stores all point dimensions and uses the first `index_dimension_count`
  /// for the index key. Pass three zeros to disable points.
  ///
  /// Returns an error for a frozen type, a count or byte width above the
  /// point limits, or more indexed dimensions than stored dimensions.
  /// With points enabled, both counts and the byte width must be positive.
  pub fn set_dimensions_with_index(
    &mut self,
    dimension_count: usize,
    index_dimension_count: usize,
    dimension_num_bytes: usize,
  ) -> Result<()> {
    self.check_if_frozen()?;

    if dimension_count > MAX_DIMENSIONS {
      return Err(LuceneError::illegal_argument(format!(
        "dimensionCount must be <= {}; got {}",
        MAX_DIMENSIONS, dimension_count
      )));
    }

    if index_dimension_count > dimension_count {
      return Err(LuceneError::illegal_argument(format!(
        "indexDimensionCount must be <= dimensionCount: {dimension_count}; got {index_dimension_count}"
      )));
    }
    if index_dimension_count > MAX_INDEX_DIMENSIONS {
      return Err(LuceneError::illegal_argument(format!(
        "indexDimensionCount must be <= {}; got {}",
        MAX_INDEX_DIMENSIONS, index_dimension_count
      )));
    }

    if dimension_num_bytes > MAX_NUM_BYTES {
      return Err(LuceneError::illegal_argument(format!(
        "dimensionNumBytes must be <= {}; got {}",
        MAX_NUM_BYTES, dimension_num_bytes
      )));
    }
    if dimension_count == 0 {
      if index_dimension_count != 0 {
        return Err(LuceneError::illegal_argument(format!(
          "when dimensionCount is 0, indexDimensionCount must be 0; got {index_dimension_count}"
        )));
      }
      if dimension_num_bytes != 0 {
        return Err(LuceneError::illegal_argument(format!(
          "when dimensionCount is 0, dimensionNumBytes must be 0; got {dimension_num_bytes}"
        )));
      }
    } else if index_dimension_count == 0 {
      return Err(LuceneError::illegal_argument(format!(
        "when dimensionCount is > 0, indexDimensionCount must be > 0; got {index_dimension_count}"
      )));
    } else if dimension_num_bytes == 0 {
      return Err(LuceneError::illegal_argument(format!(
        "when dimensionNumBytes is 0, dimensionCount must be 0; got {dimension_count}"
      )));
    }

    self.point_dimensions = PointDimensions {
      inline: [
        dimension_count as u8,
        index_dimension_count as u8,
        dimension_num_bytes as u8,
      ],
      wide: None,
    };
    Ok(())
  }

  /// Configures the dimension, encoding and similarity function for vector
  /// indexing. Rejects a frozen field type or a nonpositive dimension.
  /// The indexing chain checks the format-specific upper bound separately.
  pub fn set_vector_attributes(
    &mut self,
    num_dimensions: i32,
    encoding: VectorEncoding,
    similarity: VectorSimilarityFunction,
  ) -> Result<()> {
    self.check_if_frozen()?;
    if num_dimensions <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "vector numDimensions must be > 0; got {num_dimensions}"
      )));
    }
    let values = VectorOptions {
      dimension: num_dimensions,
      encoding,
      similarity,
    };
    if let Some(existing) = &mut self.vectors {
      *Arc::make_mut(existing) = values;
    } else {
      self.vectors = Some(Arc::new(values));
    }
    Ok(())
  }

  /// Associates codec metadata with a key and returns its previous value,
  /// or `None` for a new key. A map shared with a clone is copied on write.
  /// Returns an error if this field type is frozen.
  pub fn put_attribute<T1, T2>(&mut self, key: T1, value: T2) -> Result<Option<String>>
  where
    T1: Into<String>,
    T2: Into<String>,
  {
    let key = key.into();
    let value = value.into();
    self.check_if_frozen()?;
    match self.attributes {
      Some(ref mut attrs) => Ok(Arc::make_mut(attrs).insert(key, value)),
      None => {
        let mut attrs = HashMap::new();
        attrs.insert(key, value);
        self.attributes = Some(Arc::new(attrs));
        Ok(None)
      },
    }
  }

  /// Sets the doc values representation. Returns an error if the type is frozen.
  pub fn set_doc_values_type(&mut self, doc_values_type: DocValuesType) -> Result<()> {
    self.check_if_frozen()?;
    self.doc_values_type = doc_values_type;
    Ok(())
  }
  /// Sets whether to enable a skip index for doc values on this field.
  ///
  /// This is typically useful on fields that are part of the index sort, or
  /// that correlate with fields that are part of the index sort,
  /// so that values can be expected to be clustered in the doc ID space.
  pub fn set_doc_values_skip_index_type(
    &mut self,
    skip_index: DocValuesSkipIndexType,
  ) -> Result<()> {
    self.check_if_frozen()?;
    self.doc_values_skip_index = skip_index;
    Ok(())
  }
}

impl IndexableFieldType for FieldType {
  /// Returns true if the field's value should be stored.
  fn stored(&self) -> bool {
    self.stored
  }

  /// Returns whether the field requests tokenization when writing postings.
  fn tokenized(&self) -> bool {
    self.tokenized
  }

  /// Returns true if this field's indexed form should also be stored into
  /// term vectors.
  fn store_term_vectors(&self) -> bool {
    self.store_term_vectors
  }

  /// Returns true if this field's token character offsets should also be
  /// stored into term vectors.
  fn store_term_vector_offsets(&self) -> bool {
    self.store_term_vector_offsets
  }

  /// Returns true if this field's token positions should also be stored into
  /// term vectors.
  fn store_term_vector_positions(&self) -> bool {
    self.store_term_vector_positions
  }

  /// Returns true if this field's token payloads should also be stored into
  /// term vectors.
  fn store_term_vector_payloads(&self) -> bool {
    self.store_term_vector_payloads
  }

  /// Returns true if normalization values should be omitted for the field.
  fn omit_norms(&self) -> bool {
    self.omit_norms
  }

  /// Returns the IndexOptions, describing what should be recorded into the
  /// inverted index.
  fn index_options(&self) -> &IndexOptions {
    &self.index_options
  }

  /// Returns the configured doc values representation. The default,
  /// [`DocValuesType::None`], stores no doc values.
  fn doc_values_type(&self) -> &DocValuesType {
    &self.doc_values_type
  }

  /// Returns the DocValuesSkipIndexType.
  fn doc_values_skip_index_type(&self) -> &DocValuesSkipIndexType {
    &self.doc_values_skip_index
  }

  /// Returns the number of point dimensions.
  #[inline]
  fn point_dimension_count(&self) -> usize {
    self
      .point_dimensions
      .wide
      .as_deref()
      .map_or(usize::from(self.point_dimensions.inline[0]), |dimensions| {
        dimensions[0]
      })
  }

  /// Returns the number of dimensions used for the index key.
  #[inline]
  fn point_index_dimension_count(&self) -> usize {
    self
      .point_dimensions
      .wide
      .as_deref()
      .map_or(usize::from(self.point_dimensions.inline[1]), |dimensions| {
        dimensions[1]
      })
  }

  /// Returns the number of bytes in each dimension's values.
  #[inline]
  fn point_num_bytes(&self) -> usize {
    self
      .point_dimensions
      .wide
      .as_deref()
      .map_or(usize::from(self.point_dimensions.inline[2]), |dimensions| {
        dimensions[2]
      })
  }

  /// Returns the number of dimensions of the field's vector value.
  fn vector_dimension(&self) -> i32 {
    self.vectors().dimension
  }

  /// Returns the VectorEncoding of the field's vector value.
  fn vector_encoding(&self) -> &VectorEncoding {
    &self.vectors().encoding
  }
  /// Returns the VectorSimilarityFunction of the field's vector value.
  fn vector_similarity_function(&self) -> &VectorSimilarityFunction {
    &self.vectors().similarity
  }

  /// Returns the attributes for the field type.
  fn get_attributes(&self) -> Option<&HashMap<String, String>> {
    self.attributes.as_deref()
  }
}
impl PartialEq for FieldType {
  fn eq(&self, other: &Self) -> bool {
    self.point_dimension_count() == other.point_dimension_count()
      && self.point_index_dimension_count() == other.point_index_dimension_count()
      && self.point_num_bytes() == other.point_num_bytes()
      && self.doc_values_type == other.doc_values_type
      && self.doc_values_skip_index == other.doc_values_skip_index
      && self.index_options == other.index_options
      && self.omit_norms == other.omit_norms
      && self.store_term_vector_offsets == other.store_term_vector_offsets
      && self.store_term_vector_payloads == other.store_term_vector_payloads
      && self.store_term_vector_positions == other.store_term_vector_positions
      && self.store_term_vectors == other.store_term_vectors
      && self.stored == other.stored
      && self.tokenized == other.tokenized
  }
}

impl Eq for FieldType {}

impl Hash for FieldType {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.point_dimension_count().hash(state);
    self.point_index_dimension_count().hash(state);
    self.point_num_bytes().hash(state);
    self.doc_values_type.hash(state);
    self.doc_values_skip_index.hash(state);
    self.index_options.hash(state);
    self.omit_norms.hash(state);
    self.store_term_vector_offsets.hash(state);
    self.store_term_vector_payloads.hash(state);
    self.store_term_vector_positions.hash(state);
    self.store_term_vectors.hash(state);
    self.stored.hash(state);
    self.tokenized.hash(state);
  }
}

impl fmt::Display for FieldType {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let mut result = String::new();

    if self.stored() {
      result.push_str("stored");
    }

    if self.index_options != IndexOptions::None {
      if !result.is_empty() {
        result.push(',');
      }
      result.push_str("indexed");
      if self.tokenized() {
        result.push_str(",tokenized");
      }
      if self.store_term_vectors() {
        result.push_str(",termVector");
      }
      if self.store_term_vector_offsets() {
        result.push_str(",termVectorOffsets");
      }
      if self.store_term_vector_positions() {
        result.push_str(",termVectorPosition");
      }
      if self.store_term_vector_payloads() {
        result.push_str(",termVectorPayloads");
      }
      if self.omit_norms() {
        result.push_str(",omitNorms");
      }
      if self.index_options != IndexOptions::DocsAndFreqsAndPositions {
        result.push_str(",indexOptions=");
        write!(result, "{:?}", self.index_options)?;
      }
    }

    if self.point_dimension_count() != 0 {
      if !result.is_empty() {
        result.push(',');
      }
      result.push_str("pointDimensionCount=");
      write!(result, "{}", self.point_dimension_count())?;
      result.push_str(",pointIndexDimensionCount=");
      write!(result, "{}", self.point_index_dimension_count())?;
      result.push_str(",pointNumBytes=");
      write!(result, "{}", self.point_num_bytes())?;
    }

    if self.doc_values_type != DocValuesType::None {
      if !result.is_empty() {
        result.push(',');
      }
      result.push_str("docValuesType=");
      result.push_str(self.doc_values_type.name());
    }

    write!(f, "{result}")
  }
}
