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
use crate::core::document::fields::FieldTokenStreamEnum;
use crate::core::document::invertable_field::InvertableType;
use crate::core::document::lat_lon_shape_doc_values_field::LatLonShapeDocValuesField;
use crate::core::document::shape_doc_values::ShapeDocValuesBase;
use crate::core::document::shape_field::{DecodedTriangleType, QueryRelation};
use crate::core::document::xy_shape_doc_values_field::XYShapeDocValuesField;
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::indexable_field::{
  IndexableField, IndexingTokenStream, ReusedIndexingTokenStream,
};
use crate::core::index::{BinaryValueEnum, BytesRef};
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::Number;
use std::borrow::Cow;
use std::fmt::{Display, Formatter};
use std::sync::LazyLock;

/// A binary doc values field for geographic and Cartesian shapes.
///
/// The concrete field types are
/// [`LatLonShapeDocValuesField`] and [`XYShapeDocValuesField`].
pub struct ShapeDocValuesField<D = ()> {
  parent_field: Field<&'static FieldType>,
  // Keep the per-shape metadata out of the inline storage of every Fields variant.
  pub(super) shape_doc_values: Box<D>,
}

/// Field type for binary shape doc values.
static FIELD_TYPE: LazyLock<FieldType> = LazyLock::new(|| {
  let mut field_type = FieldType::new();
  expect_invariant!(
    field_type.set_doc_values_type(DocValuesType::Binary),
    "the built-in shape doc values field type is mutable"
  );
  expect_invariant!(
    field_type.set_omit_norms(true),
    "the built-in shape doc values field type is mutable"
  );
  field_type.freeze();
  field_type
});

impl<D: ShapeDocValuesBase<Vec<u8>>> ShapeDocValuesField<D> {
  pub(crate) fn new(name: &str, mut shape_doc_values: D) -> Self {
    // The field owns the binary value. The decoded metadata remains available without copying it.
    let parent_field = Field::new(
      name.to_owned(),
      shape_doc_values.base_mut().take_binary_value(),
      &*FIELD_TYPE,
    );
    Self {
      parent_field,
      shape_doc_values: Box::new(shape_doc_values),
    }
  }
}

impl<D> Display for ShapeDocValuesField<D> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    self.parent_field.fmt(f)
  }
}

impl<D> FieldBase for ShapeDocValuesField<D> {
  fn set_string_value<'a, T>(&mut self, value: T) -> Result<()>
  where
    T: Into<Cow<'a, str>>,
  {
    self.parent_field.set_string_value(value)
  }

  fn set_reader_value<R>(&mut self, value: R) -> Result<()>
  where
    R: Into<ReaderEnum>,
  {
    self.parent_field.set_reader_value(value)
  }

  fn set_bytes_value<'a, B>(&mut self, value: B) -> Result<()>
  where
    B: Into<BinaryValueEnum<'a>>,
  {
    // Only the underlying field bytes change. Keep the original shape metadata.
    self.parent_field.set_bytes_value(value)
  }

  fn set_byte_value(&mut self, value: u8) -> Result<()> {
    self.parent_field.set_byte_value(value)
  }

  fn set_short_value(&mut self, value: i16) -> Result<()> {
    self.parent_field.set_short_value(value)
  }

  fn set_int_value(&mut self, value: i32) -> Result<()> {
    self.parent_field.set_int_value(value)
  }

  fn set_long_value(&mut self, value: i64) -> Result<()> {
    self.parent_field.set_long_value(value)
  }

  fn set_float_value(&mut self, value: f32) -> Result<()> {
    self.parent_field.set_float_value(value)
  }

  fn set_double_value(&mut self, value: f64) -> Result<()> {
    self.parent_field.set_double_value(value)
  }

  fn set_token_stream<S>(&mut self, token_stream: S) -> Result<()>
  where
    S: Into<FieldTokenStreamEnum>,
  {
    self.parent_field.set_token_stream(token_stream)
  }
}

impl<D> IndexableField for ShapeDocValuesField<D> {
  /// Borrows the field name.
  fn name(&self) -> &str {
    self.parent_field.name()
  }

  type FieldType<'a>
    = &'a FieldType
  where
    Self: 'a;

  /// Returns the field type used for shape doc values.
  fn field_type(&self) -> Self::FieldType<'_> {
    &FIELD_TYPE
  }

  // The indexed value is binary, so the string accessor returns None.
  fn string_value(&self) -> Result<Option<Cow<'_, str>>> {
    Ok(None)
  }

  // Binary doc values do not feed the inverted index.
  fn token_stream<'a, A>(
    &'a mut self,
    _analyzer: &'a A,
    _reuse_token_stream: &'a mut Option<ReusedIndexingTokenStream>,
  ) -> Result<IndexingTokenStream<'a>>
  where
    A: Analyzer,
  {
    Ok(None)
  }

  fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>> {
    self.parent_field.binary_value()
  }

  fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>> {
    self.parent_field.take_binary_value()
  }

  fn take_string_value(&mut self) -> Result<Option<String>> {
    self.parent_field.take_string_value()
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

impl<D: ShapeDocValuesBase<Vec<u8>>> ShapeDocValuesField<D> {
  /// Returns the number of terms (tessellated triangles) for this shape.
  pub fn number_of_terms(&self) -> i32 {
    self.shape_doc_values.base().number_of_terms()
  }
}

impl ShapeDocValuesField {
  /// Always returns an illegal-state error. This entry point does not
  /// support general geometry queries. The coordinate-specific shape
  /// types provide separate slow box queries for binary doc values.
  pub fn new_geometry_query<I>(
    field: &str,
    _relation: QueryRelation,
    _geometries: I,
  ) -> Result<Query>
  where
    I: IntoIterator,
  {
    // TODO: Support general geometry queries over shape DocValues.
    Err(LuceneError::illegal_state(format!(
      "geometry queries not yet supported on shape doc values for field [{field}]"
    )))
  }
}

impl<D: ShapeDocValuesBase<Vec<u8>>> ShapeDocValuesField<D> {
  /// Returns the highest dimension (point, line, or triangle) used to compute the centroid.
  pub fn get_highest_dimension_type(&self) -> DecodedTriangleType {
    self.shape_doc_values.base().get_highest_dimension()
  }
}

/// Geometry-specific operations of a binary shape field.
pub(crate) trait ShapeDocValuesFieldBase: FieldBase + IndexableField {
  type Centroid;
  type BoundingBox;

  /// Borrows the centroid of the geometry.
  fn get_centroid(&self) -> &Self::Centroid;
  /// Borrows the bounding box of the geometry.
  fn get_bounding_box(&self) -> &Self::BoundingBox;

  /// Converts an encoded x coordinate back to the geometry’s coordinate system.
  #[allow(dead_code)]
  fn decode_x(&self, encoded: i32) -> f64;
  /// Converts an encoded y coordinate back to the geometry’s coordinate system.
  #[allow(dead_code)]
  fn decode_y(&self, encoded: i32) -> f64;
}

// Delegate both coordinate systems' field operations to the shared implementation.
macro_rules! impl_shape_doc_values_field {
  ($field:ty) => {
    impl Display for $field {
      fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        self.base.fmt(f)
      }
    }

    impl FieldBase for $field {
      fn set_string_value<'a, T>(&mut self, value: T) -> Result<()>
      where
        T: Into<Cow<'a, str>>,
      {
        self.base.set_string_value(value)
      }

      fn set_reader_value<R>(&mut self, value: R) -> Result<()>
      where
        R: Into<ReaderEnum>,
      {
        self.base.set_reader_value(value)
      }

      fn set_bytes_value<'a, B>(&mut self, value: B) -> Result<()>
      where
        B: Into<BinaryValueEnum<'a>>,
      {
        self.base.set_bytes_value(value)
      }

      fn set_byte_value(&mut self, value: u8) -> Result<()> {
        self.base.set_byte_value(value)
      }

      fn set_short_value(&mut self, value: i16) -> Result<()> {
        self.base.set_short_value(value)
      }

      fn set_int_value(&mut self, value: i32) -> Result<()> {
        self.base.set_int_value(value)
      }

      fn set_long_value(&mut self, value: i64) -> Result<()> {
        self.base.set_long_value(value)
      }

      fn set_float_value(&mut self, value: f32) -> Result<()> {
        self.base.set_float_value(value)
      }

      fn set_double_value(&mut self, value: f64) -> Result<()> {
        self.base.set_double_value(value)
      }

      fn set_token_stream<S>(&mut self, token_stream: S) -> Result<()>
      where
        S: Into<FieldTokenStreamEnum>,
      {
        self.base.set_token_stream(token_stream)
      }
    }

    impl IndexableField for $field {
      fn name(&self) -> &str {
        self.base.name()
      }

      type FieldType<'a>
        = &'a FieldType
      where
        Self: 'a;

      fn field_type(&self) -> Self::FieldType<'_> {
        self.base.field_type()
      }

      fn string_value(&self) -> Result<Option<Cow<'_, str>>> {
        self.base.string_value()
      }

      fn token_stream<'a, A>(
        &'a mut self,
        analyzer: &'a A,
        reuse_token_stream: &'a mut Option<ReusedIndexingTokenStream>,
      ) -> Result<IndexingTokenStream<'a>>
      where
        A: Analyzer,
      {
        self.base.token_stream(analyzer, reuse_token_stream)
      }

      fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>> {
        self.base.binary_value()
      }

      fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>> {
        self.base.take_binary_value()
      }

      fn take_string_value(&mut self) -> Result<Option<String>> {
        self.base.take_string_value()
      }

      fn take_reader_value(&mut self) -> Result<Option<ReaderEnum>> {
        self.base.take_reader_value()
      }

      fn numeric_value(&self) -> Result<Option<Number>> {
        self.base.numeric_value()
      }

      type StoredValue<'a>
        = &'a FieldDataEnum
      where
        Self: 'a;

      fn stored_value(&self) -> Result<Option<Self::StoredValue<'_>>> {
        self.base.stored_value()
      }

      fn invertable_type(&self) -> &InvertableType {
        self.base.invertable_type()
      }
    }

    impl $field {
      /// Returns the number of terms in the tessellation.
      pub fn number_of_terms(&self) -> i32 {
        self.base.number_of_terms()
      }

      /// Returns the highest dimension used to compute the centroid.
      pub fn get_highest_dimension_type(&self) -> DecodedTriangleType {
        self.base.get_highest_dimension_type()
      }
    }
  };
}

impl_shape_doc_values_field!(LatLonShapeDocValuesField);
impl_shape_doc_values_field!(XYShapeDocValuesField);
