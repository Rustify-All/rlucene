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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::feature_double_values_source::FeatureDoubleValuesSource;
use crate::core::document::field::{Field, FieldBase, FieldDataEnum, IndexingTokenStreamEnum3};
use crate::core::document::field_type::FieldType;
use crate::core::document::invertable_field::InvertableType;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::indexable_field::{
  IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
};
use crate::core::index::{BinaryValueEnum, BytesRef};
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::{Number, format_java_float};
use std::borrow::Cow;
use std::fmt::{self, Formatter};
use std::sync::LazyLock;

/// A field for storing static scoring factors such as PageRank in documents.
///
/// Feature values are encoded as term frequencies. This lets queries skip
/// non-competitive documents when the total hit count is not required.
/// Store factors positively correlated with the score. For an inverse factor
/// such as URL length, store its reciprocal.
///
/// Only the top 9 significant bits are retained, giving a relative precision
/// of 2^-8 (0.00390625).
pub struct FeatureField {
  parent_field: Field,
  feature_value: f32,
}

static FIELD_TYPE: LazyLock<FieldType> = LazyLock::new(|| {
  let mut ft = FieldType::new();
  expect_invariant!(ft.set_tokenized(false), "feature field type is mutable");
  expect_invariant!(ft.set_omit_norms(true), "feature field type is mutable");
  expect_invariant!(
    ft.set_index_options(IndexOptions::DocsAndFreqs),
    "features store frequencies"
  );
  ft.freeze();
  ft
});

static FIELD_TYPE_STORE_TERM_VECTORS: LazyLock<FieldType> = LazyLock::new(|| {
  let mut ft = expect_invariant!(
    FieldType::from_ref(&*FIELD_TYPE),
    "valid feature field type"
  );
  expect_invariant!(
    ft.set_store_term_vectors(true),
    "feature field type is mutable"
  );
  ft.freeze();
  ft
});

impl FeatureField {
  /// Creates a feature. All features may share one field. The feature name
  /// is indexed as a term and its value must be positive, finite and normal.
  pub fn new<'a, F: Into<Cow<'static, str>>, N: Into<Cow<'a, str>>>(
    field_name: F,
    feature_name: N,
    feature_value: f32,
  ) -> Result<Self> {
    Self::with_store_term_vectors(field_name, feature_name, feature_value, false)
  }

  /// Creates a feature, optionally storing term vectors.
  pub fn with_store_term_vectors<'a, F: Into<Cow<'static, str>>, N: Into<Cow<'a, str>>>(
    field_name: F,
    feature_name: N,
    feature_value: f32,
    store_term_vectors: bool,
  ) -> Result<Self> {
    let field_type = if store_term_vectors {
      FIELD_TYPE_STORE_TERM_VECTORS.clone()
    } else {
      FIELD_TYPE.clone()
    };
    let mut field = Self {
      parent_field: Field::from_string(field_name, feature_name, field_type)?,
      feature_value: 0.0,
    };
    field.set_feature_value(feature_value)?;
    Ok(field)
  }

  /// Updates the feature value of this field.
  pub fn set_feature_value(&mut self, feature_value: f32) -> Result<()> {
    if !feature_value.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "featureValue must be finite, got: {} for feature {} on field {}",
        format_java_float(feature_value),
        self.parent_field.fields_data,
        self.name()
      )));
    }
    if feature_value < f32::MIN_POSITIVE {
      return Err(LuceneError::illegal_argument(format!(
        "featureValue must be a positive normal float, got: {} for feature {} on field {} which is less than the minimum positive normal float: {}",
        format_java_float(feature_value),
        self.parent_field.fields_data,
        self.name(),
        format_java_float(f32::MIN_POSITIVE)
      )));
    }
    self.feature_value = feature_value;
    Ok(())
  }
}

impl IndexableField for FeatureField {
  fn name(&self) -> &str {
    self.parent_field.name()
  }

  type FieldType<'a>
    = &'a FieldType
  where
    Self: 'a;

  fn field_type(&self) -> Self::FieldType<'_> {
    self.parent_field.field_type()
  }

  fn token_stream<'a, A: Analyzer>(
    &'a mut self,
    _analyzer: &'a A,
    reuse: &'a mut Option<ReusedIndexingTokenStream>,
  ) -> Result<IndexingTokenStream<'a>> {
    if !matches!(reuse, Some(ReusedIndexingTokenStream::Feature(_))) {
      *reuse = Some(ReusedIndexingTokenStream::Feature(FeatureTokenStream::new()));
    }
    let Some(ReusedIndexingTokenStream::Feature(stream)) = reuse else {
      return Err(LuceneError::illegal_state("expected a FeatureTokenStream"));
    };
    let freq_bits = self.feature_value.to_bits();
    let name = self
      .string_value()?
      .ok_or_else(|| LuceneError::illegal_state("missing feature name"))?;
    stream.set_values(&name, (freq_bits >> 15) as i32);
    Ok(reuse.as_mut().map(IndexingTokenStreamEnum3::Reused))
  }

  fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>> {
    self.parent_field.binary_value()
  }

  fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>> {
    self.parent_field.take_binary_value()
  }

  fn string_value(&self) -> Result<Option<Cow<'_, str>>> {
    self.parent_field.string_value()
  }

  fn take_string_value(&mut self) -> Result<Option<String>> {
    self.parent_field.take_string_value()
  }

  fn get_char_sequence_value(&self) -> Result<Option<Cow<'_, str>>> {
    self.parent_field.get_char_sequence_value()
  }

  fn take_reader_value(&mut self) -> Result<Option<ReaderEnum>> {
    self.parent_field.take_reader_value()
  }

  fn numeric_value(&self) -> Result<Option<Number>> {
    self.parent_field.numeric_value()
  }

  type StoredValue<'a>
    = &'a FieldDataEnum
  where
    Self: 'a;

  fn stored_value(&self) -> Result<Option<Self::StoredValue<'_>>> {
    self.parent_field.stored_value()
  }

  fn invertable_type(&self) -> &InvertableType {
    self.parent_field.invertable_type()
  }
}

impl fmt::Display for FeatureField {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.parent_field.fmt(f)
  }
}

impl FieldBase for FeatureField {
  fn set_string_value<'a, T: Into<Cow<'a, str>>>(&mut self, value: T) -> Result<()> {
    self.parent_field.set_string_value(value)
  }
}

impl FeatureField {
  /// Returns the feature value, for example when deduplicating features
  /// that share a name.
  pub fn get_feature_value(&self) -> f32 {
    self.feature_value
  }
}

pub struct FeatureTokenStream {
  attrs: Attributes,
  used: bool,
  value: String,
  freq: i32,
}

impl FeatureTokenStream {
  fn new() -> Self {
    Self {
      attrs: Attributes::default(),
      used: true,
      value: String::new(),
      freq: 0,
    }
  }

  /// Sets the term and its encoded frequency.
  fn set_values(&mut self, value: &str, freq: i32) {
    self.value.clear();
    self.value.push_str(value);
    self.freq = freq;
  }
}

impl TokenStream for FeatureTokenStream {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.used {
      return Ok(false);
    }
    self.attrs.clear_attributes()?;
    self.attrs.append_str(Some(&self.value))?;
    self.attrs.set_term_frequency(self.freq)?;
    self.used = true;
    Ok(true)
  }

  fn reset(&mut self) -> Result<()> {
    self.used = false;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.default_end()
  }

  fn get_attribute_source(&self) -> &Attributes {
    &self.attrs
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    &mut self.attrs
  }
}

impl Closeable for FeatureTokenStream {
  fn close(&mut self) -> Result<()> {
    self.value.clear();
    Ok(())
  }
}

impl FeatureField {
  pub(crate) const MAX_FREQ: i32 = (f32::MAX.to_bits() >> 15) as i32;

  pub(crate) fn decode_feature_value(freq: f32) -> f32 {
    if freq > Self::MAX_FREQ as f32 {
      // This never happens in practice, but SimScorer callers may pass f32::MAX
      // to compute the maximum score, so we need to be consistent.
      return f32::MAX;
    }
    let tf = freq as i32; // lossless
    let feature_bits = (tf as u32) << 15;
    f32::from_bits(feature_bits)
  }

  /// Creates a value source for reading a feature from this field.
  pub fn new_double_values<F: Into<String>, N: AsRef<str>>(
    field: F,
    feature_name: N,
  ) -> FeatureDoubleValuesSource {
    FeatureDoubleValuesSource::new(field, feature_name)
  }
}
