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
use crate::core::index::doc_values_skip_index_type::DocValuesSkipIndexType;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::point_values::{MAX_INDEX_DIMENSIONS, MAX_NUM_BYTES};
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use parking_lot::Mutex;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicI64};

/// Describes one field in a segment, including its postings, doc values, point
/// and vector settings. Readers can share metadata. Schema setters use exclusive
/// access, while atomic flags, the update generation and the attribute map can
/// be updated through shared references.
///
/// Use [`Self::new`] to validate a field. Derived [`Default`] values bypass validation.
#[derive(Default)]
pub struct FieldInfo {
  /// Name used to identify this field across segments.
  pub name: String,

  /// Field number in this segment.
  pub number: i32,
  doc_values_type: DocValuesType,
  doc_values_skip_index: DocValuesSkipIndexType,
  omit_norms: bool, // omit norms associated with indexed fields
  pub(crate) index_options: IndexOptions,
  attributes: Mutex<Arc<HashMap<String, String>>>,
  dv_gen: AtomicI64,
  /// Compact point metadata in the order data dimensions, indexed dimensions,
  /// then bytes per dimension. Use the accessors to include the wide representation.
  /// See [`PointsFormat`](crate::core::codecs::points_format::PointsFormat).
  point_dimensions: [u8; 3],
  // The constructor stores the original triple here if any component exceeds u8::MAX.
  wide_point_dimensions: Option<Box<[usize; 3]>>,
  // A positive dimension indicates that this field indexes vectors.
  vector_dimension: i32,
  custom_vector_encoding: Option<Box<VectorEncoding>>,
  float_vector_encoding: bool,
  vector_similarity_function: VectorSimilarityFunction,
  // Whether this field marks soft-deleted documents.
  soft_deletes_field: bool,
  is_parent_field: bool,
  store_payloads: AtomicBool, /* whether this field stores payloads together
                               * with term positions  */
  // True if term vectors are enabled for this field.
  store_term_vector: AtomicBool,
}
pub(crate) static EMPTY_FIELD_ATTRIBUTES: std::sync::LazyLock<Arc<HashMap<String, String>>> =
  std::sync::LazyLock::new(Arc::default);

impl FieldInfo {
  /// Creates a new instance. Attribute snapshots may be shared until either instance
  /// changes an attribute, when the map is copied on write.
  #[allow(clippy::too_many_arguments)]
  pub fn new<T, A>(
    name: T,
    number: i32,
    store_term_vector: bool,
    omit_norms: bool,
    store_payloads: bool,
    index_options: IndexOptions,
    doc_values: DocValuesType,
    doc_values_skip_index: DocValuesSkipIndexType,
    dv_gen: i64,
    attributes: A,
    point_dimension_count: usize,
    point_index_dimension_count: usize,
    point_num_bytes: usize,
    vector_dimension: i32,
    vector_encoding: VectorEncoding,
    vector_similarity_function: VectorSimilarityFunction,
    soft_deletes_field: bool,
    is_parent_field: bool,
  ) -> Result<Self>
  where
    T: Into<String>,
    A: Into<Arc<HashMap<String, String>>>,
  {
    let doc_values_type = doc_values;

    let (store_term_vector, store_payloads, omit_norms) = if index_options != IndexOptions::None {
      (store_term_vector, store_payloads, omit_norms)
    } else {
      // Keep postings-related flags at their defaults when the field is not indexed.
      (false, false, false)
    };
    let attributes = Mutex::new(attributes.into());
    let (custom_vector_encoding, float_vector_encoding) = match vector_encoding {
      VectorEncoding::BYTE(1) => (None, false),
      VectorEncoding::FLOAT32(4) => (None, true),
      encoding => (Some(Box::new(encoding)), false),
    };

    let dimensions = [
      point_dimension_count,
      point_index_dimension_count,
      point_num_bytes,
    ];
    let (point_dimensions, wide_point_dimensions) = match dimensions.map(u8::try_from) {
      [Ok(count), Ok(index_count), Ok(bytes)] => ([count, index_count, bytes], None),
      _ => ([0; 3], Some(Box::new(dimensions))),
    };
    let v = FieldInfo {
      name: name.into(),
      number,
      doc_values_type,
      doc_values_skip_index,
      omit_norms,
      index_options,
      attributes,
      dv_gen: AtomicI64::new(dv_gen),
      point_dimensions,
      wide_point_dimensions,
      vector_dimension,
      custom_vector_encoding,
      float_vector_encoding,
      vector_similarity_function,
      soft_deletes_field,
      is_parent_field,
      store_payloads: AtomicBool::new(store_payloads),
      store_term_vector: AtomicBool::new(store_term_vector),
    };
    v.check_consistency()?;
    Ok(v)
  }

  /// Checks consistency between postings options, doc values settings, point dimensions,
  /// vector dimensions and the reserved parent and soft-delete roles.
  ///
  /// # Errors
  ///
  /// Returns an illegal-argument error for inconsistent options.
  pub fn check_consistency(&self) -> Result<()> {
    {
      if self.index_options != IndexOptions::None {
        // Cannot store payloads unless positions are indexed
        if self
          .index_options
          .cmp(&IndexOptions::DocsAndFreqsAndPositions)
          == Ordering::Less
          && self.store_payloads.load(Relaxed)
        {
          return Err(LuceneError::illegal_argument(format!(
            "indexed field '{}' cannot have payloads without positions",
            self.name
          )));
        }
      } else {
        if self.store_term_vector.load(Relaxed) {
          return Err(LuceneError::illegal_argument(format!(
            "non-indexed field '{}' cannot store term vectors",
            self.name
          )));
        }
        if self.store_payloads.load(Relaxed) {
          return Err(LuceneError::illegal_argument(format!(
            "non-indexed field '{}' cannot store payloads",
            self.name
          )));
        }
        if self.omit_norms {
          return Err(LuceneError::illegal_argument(format!(
            "non-indexed field '{}' cannot omit norms",
            self.name
          )));
        }
      }
    }

    if !self
      .doc_values_skip_index
      .is_compatible_with(self.doc_values_type)
    {
      return Err(LuceneError::illegal_argument(format!(
        "field '{}' cannot have docValuesSkipIndexType={:?} with doc values type {:?}",
        self.name, self.doc_values_skip_index, self.doc_values_type
      )));
    }
    if self.dv_gen.load(std::sync::atomic::Ordering::Relaxed) != -1
      && self.doc_values_type == DocValuesType::None
    {
      return Err(LuceneError::illegal_argument(format!(
        "field '{}' cannot have a docvalues update generation without having docvalues",
        self.name
      )));
    }

    if self.get_point_dimension_count() != 0 && self.get_point_num_bytes() == 0 {
      return Err(LuceneError::illegal_argument(format!(
        "pointNumBytes must be > 0 when pointDimensionCount={} (field: '{}')",
        self.get_point_dimension_count(),
        self.name
      )));
    }
    if self.get_point_index_dimension_count() != 0 && self.get_point_dimension_count() == 0 {
      return Err(LuceneError::illegal_argument(format!(
        "pointIndexDimensionCount must be 0 when pointDimensionCount=0 (field: '{}')",
        self.name
      )));
    }
    if self.get_point_num_bytes() != 0 && self.get_point_dimension_count() == 0 {
      return Err(LuceneError::illegal_argument(format!(
        "pointDimensionCount must be > 0 when pointNumBytes={} (field: '{}')",
        self.get_point_num_bytes(),
        self.name
      )));
    }

    if self.vector_dimension < 0 {
      return Err(LuceneError::illegal_argument(format!(
        "vectorDimension must be >=0; got {} (field: '{}')",
        self.vector_dimension, self.name
      )));
    }

    if self.soft_deletes_field && self.is_parent_field {
      return Err(LuceneError::illegal_argument(format!(
        "field can't be used as soft-deletes field and parent document field (field: '{}')",
        self.name
      )));
    }

    Ok(())
  }
  /// Compares postings options, doc values and skip index types, point dimensions and
  /// vector settings. Indexed fields must also agree on term vectors and omitted norms.
  ///
  /// # Errors
  ///
  /// Returns an illegal-argument error if any of these schema settings differ.
  pub fn verify_same_schema(&self, other: &FieldInfo) -> Result<()> {
    let field_name = &self.name;

    Self::verify_same_index_options(field_name, &self.index_options, &other.index_options)?;

    if self.index_options != IndexOptions::None {
      Self::verify_same_omit_norms(field_name, self.omit_norms, other.omit_norms)?;
      Self::verify_same_store_term_vectors(
        field_name,
        self.store_term_vector.load(Relaxed),
        other.store_term_vector.load(Relaxed),
      )?;
    }

    Self::verify_same_doc_values_type(field_name, &self.doc_values_type, &other.doc_values_type)?;
    Self::verify_same_doc_values_skip_index(
      field_name,
      &self.doc_values_skip_index,
      &other.doc_values_skip_index,
    )?;
    Self::verify_same_points_options(
      field_name,
      self.get_point_dimension_count(),
      self.get_point_index_dimension_count(),
      self.get_point_num_bytes(),
      other.get_point_dimension_count(),
      other.get_point_index_dimension_count(),
      other.get_point_num_bytes(),
    )?;
    Self::verify_same_vector_options(
      field_name,
      self.vector_dimension,
      self.get_vector_encoding(),
      &self.vector_similarity_function,
      other.vector_dimension,
      other.get_vector_encoding(),
      &other.vector_similarity_function,
    )?;

    Ok(())
  }

  /// Checks that both definitions of the field use the same index options.
  pub(crate) fn verify_same_index_options(
    field_name: &str,
    index_options1: &IndexOptions,
    index_options2: &IndexOptions,
  ) -> Result<()> {
    if index_options1 != index_options2 {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change field \"{field_name}\" from index options={index_options1:?} to inconsistent index options={index_options2:?}"
      )));
    }
    Ok(())
  }

  /// Checks that the doc values type has not changed.
  pub(crate) fn verify_same_doc_values_type(
    field_name: &str,
    doc_values_type1: &DocValuesType,
    doc_values_type2: &DocValuesType,
  ) -> Result<()> {
    if doc_values_type1 != doc_values_type2 {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change field \"{field_name}\" from doc values type={doc_values_type1:?} to inconsistent doc values type={doc_values_type2:?}"
      )));
    }
    Ok(())
  }

  /// Checks that the doc values skip index types agree.
  pub(crate) fn verify_same_doc_values_skip_index(
    field_name: &str,
    skip_index1: &DocValuesSkipIndexType,
    skip_index2: &DocValuesSkipIndexType,
  ) -> Result<()> {
    if skip_index1 != skip_index2 {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change field \"{field_name}\" from docValuesSkipIndexType={skip_index1:?} to inconsistent docValuesSkipIndexType={skip_index2:?}"
      )));
    }
    Ok(())
  }

  /// Checks that both definitions agree on whether to store term vectors.
  pub(crate) fn verify_same_store_term_vectors(
    field_name: &str,
    store_term_vector1: bool,
    store_term_vector2: bool,
  ) -> Result<()> {
    if store_term_vector1 != store_term_vector2 {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change field \"{field_name}\" from storeTermVector={store_term_vector1} to inconsistent storeTermVector={store_term_vector2}"
      )));
    }
    Ok(())
  }

  /// Checks that both definitions agree on whether to omit norms.
  pub(crate) fn verify_same_omit_norms(
    field_name: &str,
    omit_norms1: bool,
    omit_norms2: bool,
  ) -> Result<()> {
    if omit_norms1 != omit_norms2 {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change field \"{field_name}\" from omitNorms={omit_norms1} to inconsistent omitNorms={omit_norms2}"
      )));
    }
    Ok(())
  }

  /// Checks the total and indexed dimension counts and the number of bytes per dimension.
  pub(crate) fn verify_same_points_options(
    field_name: &str,
    point_dimension_count1: usize,
    index_dimension_count1: usize,
    num_bytes1: usize,
    point_dimension_count2: usize,
    index_dimension_count2: usize,
    num_bytes2: usize,
  ) -> Result<()> {
    if point_dimension_count1 != point_dimension_count2
      || index_dimension_count1 != index_dimension_count2
      || num_bytes1 != num_bytes2
    {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change field \"{field_name}\" from points dimensionCount={point_dimension_count1}, indexDimensionCount={index_dimension_count1}, numBytes={num_bytes1} to inconsistent dimensionCount={point_dimension_count2}, indexDimensionCount={index_dimension_count2}, numBytes={num_bytes2}"
      )));
    }
    Ok(())
  }

  /// Checks that vector dimension, encoding and similarity function all agree.
  pub(crate) fn verify_same_vector_options(
    field_name: &str,
    vd1: i32,
    ve1: &VectorEncoding,
    vsf1: &VectorSimilarityFunction,
    vd2: i32,
    ve2: &VectorEncoding,
    vsf2: &VectorSimilarityFunction,
  ) -> Result<()> {
    if vd1 != vd2 || vsf1 != vsf2 || ve1 != ve2 {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change field \"{field_name}\" from vector dimension={vd1}, vector encoding={ve1:?}, vector similarity function={vsf1:?} to inconsistent vector dimension={vd2}, vector encoding={ve2:?}, vector similarity function={vsf2:?}"
      )));
    }
    Ok(())
  }

  /// Sets the point dimensions and byte width. Nonzero settings already recorded for
  /// this field must agree. The total dimension count must fit in a byte for the
  /// compact representation used here.
  pub fn set_point_dimensions(
    &mut self,
    dimension_count: usize,
    index_dimension_count: usize,
    num_bytes: usize,
  ) -> Result<()> {
    if dimension_count == 0 {
      return Err(LuceneError::illegal_argument(format!(
        "point dimension count must be >= 0; got {} for field=\"{}\"",
        dimension_count, self.name
      )));
    }
    if index_dimension_count > MAX_INDEX_DIMENSIONS {
      return Err(LuceneError::illegal_argument(format!(
        "point index dimension count must be < MAX_INDEX_DIMENSIONS  (= {}); got {} for field=\"{}\"",
        MAX_INDEX_DIMENSIONS, index_dimension_count, self.name
      )));
    }
    if index_dimension_count > dimension_count {
      return Err(LuceneError::illegal_argument(format!(
        "point index dimension count must be <= point dimension count (= {}); got {} for field=\"{}\"",
        dimension_count, index_dimension_count, self.name
      )));
    }
    if num_bytes == 0 {
      return Err(LuceneError::illegal_argument(format!(
        "point numBytes must be >= 0; got {} for field=\"{}\"",
        num_bytes, self.name
      )));
    }
    if num_bytes > MAX_NUM_BYTES {
      return Err(LuceneError::illegal_argument(format!(
        "point numBytes must be <= MAX_NUM_BYTES  (= {}); got {} for field=\"{}\"",
        MAX_NUM_BYTES, num_bytes, self.name
      )));
    }
    if self.get_point_dimension_count() != 0 && self.get_point_dimension_count() != dimension_count
    {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change point dimension count from {} to {} for field=\"{}\"",
        self.get_point_dimension_count(),
        dimension_count,
        self.name
      )));
    }
    if self.get_point_index_dimension_count() != 0
      && self.get_point_index_dimension_count() != index_dimension_count
    {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change point index dimension count from {} to {} for field=\"{}\"",
        self.get_point_index_dimension_count(),
        index_dimension_count,
        self.name
      )));
    }
    if self.get_point_num_bytes() != 0 && self.get_point_num_bytes() != num_bytes {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change point numBytes from {} to {} for field=\"{}\"",
        self.get_point_num_bytes(),
        num_bytes,
        self.name
      )));
    }

    // The checks bound the indexed dimension count and byte width. The total data
    // dimension count is also cast to u8, without a separate upper-bound check here.
    self.point_dimensions = [
      dimension_count as u8,
      index_dimension_count as u8,
      num_bytes as u8,
    ];
    self.wide_point_dimensions = None;

    self.check_consistency()
  }
  /// Returns the total number of data dimensions in each point.
  pub fn get_point_dimension_count(&self) -> usize {
    self
      .wide_point_dimensions
      .as_ref()
      .map_or(usize::from(self.point_dimensions[0]), |dimensions| {
        dimensions[0]
      })
  }

  /// Returns the number of point dimensions used for the index tree.
  pub fn get_point_index_dimension_count(&self) -> usize {
    self
      .wide_point_dimensions
      .as_ref()
      .map_or(usize::from(self.point_dimensions[1]), |dimensions| {
        dimensions[1]
      })
  }

  /// Returns the byte width of one point dimension.
  pub fn get_point_num_bytes(&self) -> usize {
    self
      .wide_point_dimensions
      .as_ref()
      .map_or(usize::from(self.point_dimensions[2]), |dimensions| {
        dimensions[2]
      })
  }

  /// Returns the vector dimension, or zero if no vectors are indexed.
  pub fn get_vector_dimension(&self) -> i32 {
    self.vector_dimension
  }

  /// Returns the vector encoding, including any custom encoding supplied at construction.
  pub fn get_vector_encoding(&self) -> &VectorEncoding {
    self
      .custom_vector_encoding
      .as_deref()
      .unwrap_or(if self.float_vector_encoding {
        &VectorEncoding::FLOAT32(4)
      } else {
        &VectorEncoding::BYTE(1)
      })
  }

  /// Returns the similarity function configured for the field's vectors.
  pub fn get_vector_similarity_function(&self) -> &VectorSimilarityFunction {
    &self.vector_similarity_function
  }

  /// Sets the doc values type. Rejects a direct change between two different nonempty
  /// types. Checks consistency with the generation and skip index after assignment.
  pub fn set_doc_values_type(&mut self, doc_values_type: DocValuesType) -> Result<()> {
    if self.doc_values_type != DocValuesType::None
      && doc_values_type != DocValuesType::None
      && self.doc_values_type != doc_values_type
    {
      return Err(LuceneError::illegal_argument(format!(
        "cannot change DocValues type from {:?} to {:?} for field \"{}\"",
        self.doc_values_type, doc_values_type, self.name
      )));
    }
    self.doc_values_type = doc_values_type;
    self.check_consistency()?;
    Ok(())
  }

  /// Returns [`IndexOptions::None`] if the field is not indexed.
  pub fn get_index_options(&self) -> &IndexOptions {
    &self.index_options
  }

  /// Returns name of this field
  pub fn get_name(&self) -> &str {
    &self.name
  }

  /// Returns the field number
  pub fn get_field_number(&self) -> i32 {
    self.number
  }

  /// Returns [`DocValuesType::None`] if the field has no doc values.
  pub fn get_doc_values_type(&self) -> &DocValuesType {
    &self.doc_values_type
  }

  /// Returns the field's doc values skip index type. [`DocValuesSkipIndexType::None`]
  /// means that the field has no skip index.
  pub fn doc_values_skip_index_type(&self) -> &DocValuesSkipIndexType {
    &self.doc_values_skip_index
  }

  /// Stores the update generation, then checks that it is consistent with the field type.
  pub fn set_doc_values_gen(&self, dv_gen: i64) -> Result<()> {
    self.dv_gen.store(dv_gen, Relaxed);
    self.check_consistency()?;
    Ok(())
  }

  /// Returns the doc values generation of this field, or -1 if no doc values
  /// updates exist for it.
  pub fn get_doc_values_gen(&self) -> i64 {
    self.dv_gen.load(Relaxed)
  }

  /// Enables term vectors, then checks that the postings settings allow them.
  pub fn set_store_term_vectors(&self) -> Result<()> {
    self.store_term_vector.store(true, Relaxed);
    self.check_consistency()?;
    Ok(())
  }

  /// Enables payloads only if positions are indexed. Leaves the flag unchanged otherwise.
  pub fn set_store_payloads(&self) -> Result<()> {
    if self.index_options >= IndexOptions::DocsAndFreqsAndPositions {
      self.store_payloads.store(true, Relaxed);
    }
    self.check_consistency()?;
    Ok(())
  }

  /// Returns true if norms are explicitly omitted for this field
  pub fn omits_norms(&self) -> bool {
    self.omit_norms
  }

  /// Disables norms for an indexed field. Returns an error if the field is unindexed.
  pub fn set_omits_norms(&mut self) -> Result<()> {
    if self.index_options == IndexOptions::None {
      return Err(LuceneError::illegal_state(
        "cannot omit norms: this field is not indexed".to_string(),
      ));
    }
    self.omit_norms = true;
    self.check_consistency()?;
    Ok(())
  }

  /// Returns whether the field is indexed with norms enabled.
  pub fn has_norms(&self) -> bool {
    self.index_options != IndexOptions::None && !self.omit_norms
  }

  /// Returns true if any payloads exist for this field.
  pub fn has_payloads(&self) -> bool {
    self.store_payloads.load(Relaxed)
  }

  /// Returns true if any term vectors exist for this field.
  #[inline]
  pub fn has_term_vectors(&self) -> bool {
    self.store_term_vector.load(Relaxed)
  }

  /// Returns whether a positive vector dimension is configured for this field.
  pub fn has_vector_values(&self) -> bool {
    self.vector_dimension > 0
  }

  /// Clones the codec attribute for `key`, or returns `None` if the key is absent.
  pub fn get_attribute(&self, key: &str) -> Option<String> {
    self.attributes.lock().get(key).cloned()
  }

  /// Stores a codec attribute and returns the previous value, or `None` for a new key.
  /// The codec can read this metadata through [`Self::get_attribute`]. Previously
  /// shared snapshots keep their old values. Keep attributes consistent between
  /// documents because a merge need not preserve conflicting values.
  pub fn put_attribute<K, V>(&self, key: K, value: V) -> Option<String>
  where
    K: Into<String>,
    V: Into<String>,
  {
    let value = value.into();
    let key = key.into();
    // Concurrent writers may update different attributes. Serialize the copy-on-write step with
    // insertion so neither update is lost.
    let mut attributes = self.attributes.lock();
    Arc::make_mut(&mut attributes).insert(key, value)
  }

  pub(crate) fn put_borrowed_attribute(&self, key: &str, value: &str) {
    let mut attributes = self.attributes.lock();
    if attributes.get(key).is_some_and(|old| old == value) {
      return;
    }
    let attributes = Arc::make_mut(&mut attributes);
    if let Some(current) = attributes.get_mut(key) {
      current.clear();
      current.push_str(value);
    } else {
      attributes.insert(key.to_string(), value.to_string());
    }
  }

  /// Returns a shared snapshot of the internal codec attributes map.
  pub fn attributes(&self) -> Arc<HashMap<String, String>> {
    self.attributes.lock().clone()
  }

  /// Returns true if this field is configured and used as the soft-deletes
  /// field.
  pub fn is_soft_deletes_field(&self) -> bool {
    self.soft_deletes_field
  }

  /// Returns true if this field is configured and used as the parent document
  /// field.
  pub fn is_parent_field(&self) -> bool {
    self.is_parent_field
  }
}
