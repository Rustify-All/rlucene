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
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
#[cfg(not(test))]
use crate::core::analysis::token_stream::TokenStreamVisitor;
use crate::core::document::feature_field::FeatureTokenStream;
use crate::core::document::field::{BinaryTokenStream, ReusedTokenStream, StringTokenStream};
use crate::core::document::field::{FieldDataEnum, IndexingTokenStreamEnum3};
use crate::core::document::fields::FieldTokenStreamEnum;
use crate::core::document::invertable_field::InvertableType;
use crate::core::index::indexable_field_type::IndexableFieldType;
use crate::core::index::{BytesRef, BytesRefValue, BytesRefValueEnum};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::Number;
use parking_lot::{ArcMutexGuard, RawMutex};
use std::borrow::{Borrow, Cow};
use std::fmt::Display;

/// Experimental interface for one indexable field. A document can supply owned
/// [`Fields`](crate::core::document::fields::Fields) through a fallible iterator
/// or lend its fields to [`IndexWriter`](crate::core::index::index_writer::IndexWriter).
pub trait IndexableField: Display {
  /// Borrows the field name.
  fn name(&self) -> &str;

  /// [`IndexableFieldType`] describing the properties of this field.
  type FieldType<'a>: IndexableFieldType
  where
    Self: 'a;
  /// Describes how this field is indexed, stored and represented in doc values.
  fn field_type(&self) -> Self::FieldType<'_>;
  /// Supplies a stream for token-based inversion, using `analyzer` when analysis
  /// is required. The result can hold an analyzer guard or borrow a field-owned
  /// or reusable stream. Token-based inversion requires `Some`. A field without
  /// postings can return `None`. Direct binary inversion bypasses this method.
  ///
  /// A previous field with the same name may have supplied `reuse_token_stream`.
  /// Check the variant before reuse because the field implementation can differ.
  fn token_stream<'a, A>(
    &'a mut self,
    analyzer: &'a A,
    reuse_token_stream: &'a mut Option<ReusedIndexingTokenStream>,
  ) -> Result<IndexingTokenStream<'a>>
  where
    A: Analyzer;
  /// Returns a binary view or encoding when available, without consuming the field.
  fn binary_value(&self) -> Result<Option<BinaryValueEnum<'_>>>;
  /// Returns an owned binary value when available. Implementations can move the
  /// bytes out of the field. Use [`Self::binary_value`] for non-consuming access.
  fn take_binary_value(&mut self) -> Result<Option<BytesRef<Vec<u8>>>>;

  /// Returns a borrowed string slice when the field owns text, or an owned
  /// string when conversion is required (for example, a numeric value).
  fn string_value(&self) -> Result<Option<Cow<'_, str>>>;
  /// Returns owned text when available. This can consume the original field value.
  /// Use [`Self::string_value`] to read without taking it.
  fn take_string_value(&mut self) -> Result<Option<String>>;
  /// Returns text when available. The default delegates to [`Self::string_value`]
  /// and can therefore include formatted numbers.
  fn get_char_sequence_value(&self) -> Result<Option<Cow<'_, str>>> {
    self.string_value()
  }

  /// Takes the input reader, if present. Supply a new reader before indexing
  /// that field again.
  fn take_reader_value(&mut self) -> Result<Option<ReaderEnum>>;

  /// Returns the numeric value when present, preserving its number type.
  fn numeric_value(&self) -> Result<Option<Number>>;

  /// Storage returned for a stored field, either borrowed or independently owned.
  type StoredValue<'a>: Borrow<FieldDataEnum>
  where
    Self: 'a;

  /// Supplies the data for stored-field output. A field marked as stored must
  /// provide a value that can be borrowed as `FieldDataEnum`.
  fn stored_value(&self) -> Result<Option<Self::StoredValue<'_>>>;

  /// Selects the inversion path for fields with postings. The indexing chain
  /// either consumes a token stream or indexes a single binary term directly.
  fn invertable_type(&self) -> &InvertableType;

  /// Returns whether this field is reserved for internal use by the writer.
  fn is_reserved(&self) -> bool {
    false
  }

  /// Borrows a floating-point vector. The default reports an unsupported operation.
  fn float_vector_value(&self) -> Result<&[f32]> {
    Err(LuceneError::unsupported_operation(""))
  }

  /// Borrows a byte vector. The default reports an unsupported operation.
  fn byte_vector_value(&self) -> Result<&[u8]> {
    Err(LuceneError::unsupported_operation(""))
  }
}

/// Stored field data returned by an enum whose variants use different ownership.
pub enum StoredValueEnum<'a> {
  Borrowed(&'a FieldDataEnum),
  Owned(FieldDataEnum),
}

impl Borrow<FieldDataEnum> for StoredValueEnum<'_> {
  fn borrow(&self) -> &FieldDataEnum {
    match self {
      Self::Borrowed(value) => value,
      Self::Owned(value) => value,
    }
  }
}

impl<'a> From<&'a FieldDataEnum> for StoredValueEnum<'a> {
  fn from(value: &'a FieldDataEnum) -> Self {
    Self::Borrowed(value)
  }
}

impl From<FieldDataEnum> for StoredValueEnum<'_> {
  fn from(value: FieldDataEnum) -> Self {
    Self::Owned(value)
  }
}

pub type IndexingTokenStream<'a> = Option<
  IndexingTokenStreamEnum3<
    ArcMutexGuard<RawMutex, AnalyzerTokenStreams>,
    &'a mut ReusedIndexingTokenStream,
    &'a mut FieldTokenStreamEnum,
  >,
>;
pub type ReusedIndexingTokenStream =
  ReusedTokenStream<BinaryTokenStream, StringTokenStream, FeatureTokenStream>;

#[cfg(not(test))]
impl<'a>
  IndexingTokenStreamEnum3<
    ArcMutexGuard<RawMutex, AnalyzerTokenStreams>,
    &'a mut ReusedIndexingTokenStream,
    &'a mut FieldTokenStreamEnum,
  >
{
  pub(crate) fn visit_after_reset<V: TokenStreamVisitor>(&mut self, visitor: V) -> V::Output {
    match self {
      Self::AnalyzerTokenStream(stream) => stream.visit_after_reset(visitor),
      Self::Reused(stream) => match &mut **stream {
        ReusedIndexingTokenStream::Binary(stream) => visitor.visit(stream),
        ReusedIndexingTokenStream::String(stream) => visitor.visit(stream),
        ReusedIndexingTokenStream::Feature(stream) => visitor.visit(stream),
      },
      Self::FieldTokenStream(stream) => match &mut **stream {
        FieldTokenStreamEnum::Dummy(stream) => visitor.visit(stream),
        FieldTokenStreamEnum::Custom(stream) => visitor.visit(stream),
      },
    }
  }
}

/// Binary field value. `Borrowed` references an existing vector-backed `BytesRef`,
/// `Slice` borrows a byte range and `Owned` carries its own vector. `Inline` keeps
/// a small encoding directly in the result.
#[derive(Debug, PartialEq, Eq)]
pub enum BinaryValueEnum<'a> {
  Borrowed(&'a BytesRef<Vec<u8>>),
  Owned(BytesRef<Vec<u8>>),
  Slice(BytesRef<&'a [u8]>),
  /// Small owned encodings. `length` must not exceed eight bytes.
  Inline {
    bytes: [u8; 8],
    length: usize,
  },
}

impl From<BytesRef<Vec<u8>>> for BinaryValueEnum<'_> {
  #[inline]
  fn from(value: BytesRef<Vec<u8>>) -> Self {
    Self::Owned(value)
  }
}

impl<'a> From<&'a BytesRef<Vec<u8>>> for BinaryValueEnum<'a> {
  #[inline]
  fn from(value: &'a BytesRef<Vec<u8>>) -> Self {
    Self::Borrowed(value)
  }
}

impl From<Vec<u8>> for BinaryValueEnum<'_> {
  #[inline]
  fn from(value: Vec<u8>) -> Self {
    let length = value.len();
    Self::Owned(BytesRef {
      bytes: value,
      offset: 0,
      length,
    })
  }
}

impl From<String> for BinaryValueEnum<'_> {
  #[inline]
  fn from(value: String) -> Self {
    Self::from(value.into_bytes())
  }
}

impl<'a> From<&'a [u8]> for BinaryValueEnum<'a> {
  #[inline]
  fn from(value: &'a [u8]) -> Self {
    Self::Slice(BytesRef {
      bytes: value,
      offset: 0,
      length: value.len(),
    })
  }
}

impl<'a> From<&'a Vec<u8>> for BinaryValueEnum<'a> {
  #[inline]
  fn from(value: &'a Vec<u8>) -> Self {
    Self::from(value.as_slice())
  }
}

impl<'a> From<&'a str> for BinaryValueEnum<'a> {
  #[inline]
  fn from(value: &'a str) -> Self {
    Self::from(value.as_bytes())
  }
}

impl<'a> From<&'a String> for BinaryValueEnum<'a> {
  #[inline]
  fn from(value: &'a String) -> Self {
    Self::from(value.as_bytes())
  }
}

impl<const N: usize> From<[u8; N]> for BinaryValueEnum<'_> {
  #[inline]
  fn from(value: [u8; N]) -> Self {
    Self::from(Vec::from(value))
  }
}

impl<'a, const N: usize> From<&'a [u8; N]> for BinaryValueEnum<'a> {
  #[inline]
  fn from(value: &'a [u8; N]) -> Self {
    Self::from(value.as_slice())
  }
}

impl<'a> BinaryValueEnum<'a> {
  /// Adapts the value to a vector-backed `BytesRef`. Existing vector storage stays
  /// borrowed or owned. Slice and inline encodings are copied.
  pub fn into_cow(self) -> Cow<'a, BytesRef<Vec<u8>>> {
    match self {
      Self::Borrowed(value) => Cow::Borrowed(value),
      Self::Owned(value) => Cow::Owned(value),
      Self::Slice(value) => Cow::Owned(BytesRef::from(value.as_bytes().to_vec())),
      Self::Inline { bytes, length } => Cow::Owned(BytesRef::from(bytes[..length].to_vec())),
    }
  }

  /// Moves an owned value, clones a borrowed vector-backed value or copies the
  /// selected bytes of a slice or inline encoding.
  pub fn into_owned(self) -> BytesRef<Vec<u8>> {
    match self {
      Self::Borrowed(value) => value.clone(),
      Self::Owned(value) => value,
      Self::Slice(value) => BytesRef::from(value.as_bytes().to_vec()),
      Self::Inline { bytes, length } => BytesRef::from(bytes[..length].to_vec()),
    }
  }

  #[inline(always)]
  pub fn as_bytes_ref(&self) -> BytesRef<&[u8]> {
    match self {
      Self::Borrowed(value) => value.as_bytes_ref(),
      Self::Owned(value) => value.as_bytes_ref(),
      Self::Slice(value) => value.as_bytes_ref(),
      Self::Inline { bytes, length } => BytesRef {
        bytes,
        offset: 0,
        length: *length,
      },
    }
  }

  #[inline(always)]
  pub fn as_byte_slice(&self) -> &[u8] {
    match self {
      Self::Borrowed(value) => value.as_byte_slice(),
      Self::Owned(value) => value.as_byte_slice(),
      Self::Slice(value) => value.as_byte_slice(),
      Self::Inline { bytes, length } => &bytes[..*length],
    }
  }
}

impl Display for BinaryValueEnum<'_> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    Display::fmt(&self.as_bytes_ref(), f)
  }
}

impl<'a> BytesRefValue<'a> for BinaryValueEnum<'a> {
  #[inline(always)]
  fn as_bytes_ref(&self) -> BytesRef<&[u8]> {
    BinaryValueEnum::as_bytes_ref(self)
  }

  fn into_value(self) -> BytesRefValueEnum<'a> {
    match self {
      Self::Borrowed(value) => BytesRefValueEnum::Buffer(Cow::Borrowed(value)),
      Self::Owned(value) => BytesRefValueEnum::Buffer(Cow::Owned(value)),
      Self::Slice(value) => BytesRefValueEnum::Slice(value),
      Self::Inline { bytes, length } => {
        BytesRefValueEnum::Buffer(Cow::Owned(BytesRef::from(bytes[..length].to_vec())))
      },
    }
  }
}
