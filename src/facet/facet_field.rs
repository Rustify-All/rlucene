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
use crate::core::document::field::{Field, FieldBase, FieldDataEnum};
use crate::core::document::field_type::FieldType;
use crate::core::document::invertable_field::InvertableType;
use crate::core::index::indexable_field::{
  IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
};
use crate::core::index::{BinaryValueEnum, BytesRef};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::Number;
use crate::facet::sortedset::SortedSetDocValuesFacetField;
use crate::facet::taxonomy::{
  AssociationFacetField, FloatAssociationFacetField, IntAssociationFacetField,
};
use std::borrow::Cow;
use std::fmt::{self, Display, Formatter};
use std::sync::LazyLock;

/// Placeholder field type. The index field type is determined when building the document.
pub static TYPE: LazyLock<FieldType> = LazyLock::new(FieldType::new);

/// Add one placeholder per facet label to a document. Before sending the document to an index
/// writer, translate these placeholders into ordinary index fields. In Lucene this is the
/// document-building step of `FacetsConfig`. The Rust configuration here covers dimension
/// settings and path encoding.
pub struct FacetField {
  parent_field: Field<&'static FieldType>,
  /// Dimension for this field.
  pub dim: String,
  /// Path within the dimension.
  pub path: Vec<String>,
}

impl FacetField {
  /// Create a facet field with a nonempty path.
  pub fn new<'a, D, S>(dim: D, path: &[S]) -> Result<Self>
  where
    D: Into<Option<&'a str>>,
    S: Copy + Into<Option<&'a str>>,
  {
    let parent_field = Field::new("dummy", FieldDataEnum::Dummy(()), &*TYPE);
    let dim = Self::verify_label(dim)?;
    let mut labels = Vec::with_capacity(path.len());
    for &label in path {
      labels.push(Self::verify_label(label)?.to_owned());
    }
    if path.is_empty() {
      return Err(LuceneError::illegal_argument(
        "path must have at least one element",
      ));
    }
    Ok(Self {
      parent_field,
      dim: dim.to_owned(),
      path: labels,
    })
  }
}

impl Display for FacetField {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "FacetField(dim={} path=[{}])",
      self.dim,
      self.path.join(", ")
    )
  }
}

impl FacetField {
  /// Verify that a label is present and nonempty, returning the validated slice.
  pub fn verify_label<'a, S: Into<Option<&'a str>>>(label: S) -> Result<&'a str> {
    let label = label.into();
    if let Some(s) = label
      && !s.is_empty()
    {
      return Ok(s);
    }
    Err(LuceneError::illegal_argument(format!(
      "empty or null components not allowed; got: {}",
      label.unwrap_or("null")
    )))
  }
}

// Delegate IndexableField operations to the wrapped field. Numeric associations delegate through
// their byte-valued association first.
macro_rules! impl_facet_field {
  ($name:ty, $base:ident) => {
    impl IndexableField for $name {
      fn name(&self) -> &str {
        self.$base.name()
      }
      type FieldType<'a> = &'a FieldType;
      fn field_type(&self) -> Self::FieldType<'_> {
        self.$base.field_type()
      }
      fn token_stream<'a, A: Analyzer>(
        &'a mut self,
        analyzer: &'a A,
        reuse: &'a mut Option<ReusedIndexingTokenStream>,
      ) -> Result<IndexingTokenStream<'a>> {
        self.$base.token_stream(analyzer, reuse)
      }
      fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>> {
        self.$base.binary_value()
      }
      fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>> {
        self.$base.take_binary_value()
      }
      fn string_value(&self) -> Result<Option<Cow<'_, str>>> {
        self.$base.string_value()
      }
      fn take_string_value(&mut self) -> Result<Option<String>> {
        self.$base.take_string_value()
      }
      fn take_reader_value(&mut self) -> Result<Option<ReaderEnum>> {
        self.$base.take_reader_value()
      }
      fn numeric_value(&self) -> Result<Option<Number>> {
        self.$base.numeric_value()
      }
      type StoredValue<'a> = &'a FieldDataEnum;
      fn stored_value(&self) -> Result<Option<Self::StoredValue<'_>>> {
        self.$base.stored_value()
      }
      fn invertable_type(&self) -> &InvertableType {
        self.$base.invertable_type()
      }
    }
    impl FieldBase for $name {}
  };
}

impl_facet_field!(FacetField, parent_field);
impl_facet_field!(SortedSetDocValuesFacetField, parent_field);
impl_facet_field!(AssociationFacetField, parent_field);
impl_facet_field!(IntAssociationFacetField, base);
impl_facet_field!(FloatAssociationFacetField, base);
