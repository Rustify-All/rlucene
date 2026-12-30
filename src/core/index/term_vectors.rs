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
use crate::core::codecs::term_vectors_reader::DefaultTermVectorsReader;
use crate::core::index::dummy::dummy_fields::DummyFields;
use crate::core::index::fields::{Fields, FieldsEnum2};
use crate::core::index::terms::{Terms, TermsEnum2};
use crate::core::store::dummy::dummy_index_input::DummyIndexInput;
use crate::core::store::index_input::IndexInput;
use crate::core::util::error::lucene_error::{LuceneError, Result};

pub trait RawTermVectors {
  type IndexInput: IndexInput;
  fn raw_term_vectors_mut(&mut self) -> Result<&mut DefaultTermVectorsReader<Self::IndexInput>>;
  fn raw_term_vectors(&self) -> Result<&DefaultTermVectorsReader<Self::IndexInput>>;
}
/// Reads term vectors. Use each reader on the thread that acquired it.
pub trait TermVectors: RawTermVectors {
  /// Hints that the given document will be read soon. The default does nothing. Codecs
  /// can use [`IndexInput::prefetch`] to overlap I/O for several documents.
  ///
  /// Keep the prefetched data small enough to fit in the page cache. For large requests,
  /// prefetch a batch and read it with [`Self::get`] before prefetching the next batch.
  fn prefetch(&mut self, _doc_id: i32) -> Result<()> {
    Ok(())
  }
  /// The associated [`Fields`] type.
  type Fields: Fields;
  /// Returns the term vectors for `doc`, or `None` if none were indexed.
  /// The [`Fields`] view acts like a single-document inverted index with
  /// document ID zero. When offsets were stored, read them with the postings
  /// iterator's `start_offset` and `end_offset` methods after advancing a position.
  fn get(&mut self, doc: i32) -> Result<Option<Self::Fields>>;
  /// Term dictionary type used for term vectors.
  type Terms: Terms;
  /// Returns the terms for `field` in the vector for `doc`. A missing vector
  /// or a missing field yields `None`.
  fn get_field_terms(
    &mut self,
    doc: i32,
    field: &str,
  ) -> Result<Option<<Self::Fields as Fields>::Terms>>;
  /// Looks up the field only when the document has a term vector.
  fn default_get_field_terms(
    &mut self,
    doc: i32,
    field: &str,
  ) -> Result<Option<<Self::Fields as Fields>::Terms>> {
    match self.get(doc)? {
      Some(fields) => fields.terms(field),
      None => Ok(None),
    }
  }
}
/// An empty view that returns `None` for every document and field. There is no underlying
/// raw term-vector reader.
#[derive(Default)]
pub struct EmptyTermVectors;

impl RawTermVectors for EmptyTermVectors {
  type IndexInput = DummyIndexInput;

  fn raw_term_vectors_mut(&mut self) -> Result<&mut DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available".to_string(),
    ))
  }

  fn raw_term_vectors(&self) -> Result<&DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available".to_string(),
    ))
  }
}

impl TermVectors for EmptyTermVectors {
  type Fields = DummyFields;

  fn get(&mut self, _doc: i32) -> Result<Option<Self::Fields>> {
    Ok(None)
  }
  type Terms = <Self::Fields as Fields>::Terms;

  fn get_field_terms(
    &mut self,
    doc: i32,
    field: &str,
  ) -> Result<Option<<Self::Fields as Fields>::Terms>> {
    self.default_get_field_terms(doc, field)
  }
}

pub enum OptionalTermVectors<T> {
  /// Supplies no term vectors for any document.
  Empty,
  Reader(T),
}

impl<T> RawTermVectors for OptionalTermVectors<T> {
  type IndexInput = DummyIndexInput;

  fn raw_term_vectors_mut(&mut self) -> Result<&mut DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available".to_string(),
    ))
  }

  fn raw_term_vectors(&self) -> Result<&DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available".to_string(),
    ))
  }
}

impl<T> TermVectors for OptionalTermVectors<T>
where
  T: TermVectors,
{
  type Fields = T::Fields;
  type Terms = <T::Fields as Fields>::Terms;

  fn prefetch(&mut self, doc_id: i32) -> Result<()> {
    match self {
      Self::Empty => Ok(()),
      Self::Reader(reader) => reader.prefetch(doc_id),
    }
  }

  fn get(&mut self, doc: i32) -> Result<Option<Self::Fields>> {
    match self {
      Self::Empty => Ok(None),
      Self::Reader(reader) => reader.get(doc),
    }
  }

  fn get_field_terms(
    &mut self,
    doc: i32,
    field: &str,
  ) -> Result<Option<<Self::Fields as Fields>::Terms>> {
    match self {
      Self::Empty => Ok(None),
      Self::Reader(reader) => reader.get_field_terms(doc, field),
    }
  }
}

macro_rules! either_term_vectors {
    ($vis:vis $name:ident => { fe: $fe:ident, te: $te:ident } { $( $Variant:ident : $T:ident ),+ $(,)? }) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> TermVectors for $name<$( $T ),+>
        where
            $( $T: TermVectors ),+
        {
            type Fields = $fe<$( <$T as TermVectors>::Fields ),+>;

            type Terms = $te<$( <<$T as TermVectors>::Fields as Fields>::Terms ),+>;

            fn prefetch(&mut self, doc_id: i32) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.prefetch(doc_id), )+
                }
            }

            fn get(&mut self, doc: i32) -> Result<Option<Self::Fields>> {
                match self {
                    $(
                        Self::$Variant(inner) => {
                            let fields = inner.get(doc)?;
                            Ok(fields.map($fe::$Variant))
                        }
                    ),+
                }
            }

            fn get_field_terms(
                &mut self,
                doc: i32,
                field: &str,
            ) -> Result<Option<<Self::Fields as Fields>::Terms>> {
                match self {
                    $(
                        Self::$Variant(inner) => {
                            let terms = inner.get_field_terms(doc, field)?;
                            Ok(terms.map($te::$Variant))
                        }
                    ),+
                }
            }
        }
    };
}
either_term_vectors!(
    pub TermVectorsEnum2 => { fe: FieldsEnum2, te: TermsEnum2 } { A: A, B: B }
);

impl<A, B> RawTermVectors for TermVectorsEnum2<A, B> {
  type IndexInput = DummyIndexInput;

  fn raw_term_vectors_mut(&mut self) -> Result<&mut DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available".to_string(),
    ))
  }

  fn raw_term_vectors(&self) -> Result<&DefaultTermVectorsReader<Self::IndexInput>> {
    Err(LuceneError::illegal_state(
      "raw term vectors reader is not available".to_string(),
    ))
  }
}
