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
use crate::core::codecs::dummy::stored_fields_writer::DummyStoredFieldsWriter;
use crate::core::codecs::stored_fields_reader::DefaultStoredFieldsReader;
use crate::core::codecs::stored_fields_writer::StoredFieldsWriter;
use crate::core::document::document::Document;
use crate::core::document::document_stored_field_visitor::DocumentStoredFieldVisitor;
use crate::core::index::stored_field_visitor::StoredFieldVisitor;
use crate::core::store::dummy::dummy_index_input::DummyIndexInput;
use crate::core::store::index_input::IndexInput;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::HashSet;

pub trait RawStoredFieldsReader {
  type IndexInput: IndexInput;

  fn raw_stored_fields_mut(&mut self) -> Result<&mut DefaultStoredFieldsReader<Self::IndexInput>> {
    Err(LuceneError::unsupported_operation(
      "raw stored fields are not available",
    ))
  }

  fn raw_stored_fields(&self) -> Result<&DefaultStoredFieldsReader<Self::IndexInput>> {
    Err(LuceneError::unsupported_operation(
      "raw stored fields are not available",
    ))
  }
}

/// Reads stored fields. Use each reader on the thread that acquired it.
pub trait StoredFields: RawStoredFieldsReader {
  /// Hints that the given document will be read soon. The default does nothing. Codecs
  /// can use [`IndexInput::prefetch`] to overlap I/O for several documents.
  ///
  /// Keep the prefetched data small enough to fit in the page cache. For large requests,
  /// prefetch a batch and read it with [`Self::document`] before prefetching the next batch.
  fn prefetch(&mut self, _doc_id: i32) -> Result<()> {
    Ok(())
  }

  /// Loads every stored field of `doc_id` into a [`Document`] with a [`DocumentStoredFieldVisitor`].
  /// The stored values do not preserve the original indexing, tokenization or norm settings.
  ///
  /// This method skips the live-docs check for speed. Results for deleted documents are
  /// unspecified. If necessary, check the bits from
  /// [`get_live_docs`](crate::core::index::multi_bits::get_live_docs) first.
  ///
  /// # Errors
  /// Propagates errors from visiting the fields, including corrupt index data and I/O failures.
  fn document(&mut self, doc_id: i32) -> Result<Document> {
    let mut visitor = DocumentStoredFieldVisitor::new();
    self.document_with_visitor(doc_id, &mut visitor, Some(&mut DummyStoredFieldsWriter))?;
    Ok(visitor.get_document_owner())
  }

  /// Visits the stored fields of one document for custom processing. Use [`Self::document`]
  /// to load all fields or [`Self::document_with_fields`] to select them by name.
  fn document_with_visitor<S, V>(
    &mut self,
    doc_id: i32,
    visitor: &mut V,
    writer: Option<&mut S>,
  ) -> Result<()>
  where
    S: StoredFieldsWriter,
    V: StoredFieldVisitor;

  /// Like [`Self::document`], but uses [`DocumentStoredFieldVisitor::with_fields`] to load
  /// only the requested fields.
  fn document_with_fields(
    &mut self,
    doc_id: i32,
    fields_to_load: &HashSet<String>,
  ) -> Result<Document> {
    let mut visitor = DocumentStoredFieldVisitor::with_fields(fields_to_load);
    self.document_with_visitor(doc_id, &mut visitor, Some(&mut DummyStoredFieldsWriter))?;
    Ok(visitor.get_document_owner())
  }
}
macro_rules! either_stored_fields {
    (
        $vis:vis $name:ident { $( $Variant:ident : $T:ident ),+ $(,)? }
    ) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> StoredFields for $name<$( $T ),+>
        where
            $( $T: StoredFields ),+
        {
            fn prefetch(&mut self, doc_id: i32) -> Result<()> {
                match self {
                    $( Self::$Variant(inner) => inner.prefetch(doc_id), )+
                }
            }

            fn document(
                &mut self,
                doc_id: i32,
            ) -> Result<Document> {
                match self {
                    $( Self::$Variant(inner) => inner.document(doc_id), )+
                }
            }

            fn document_with_visitor<S, V>(
                &mut self,
                doc_id: i32,
                visitor: &mut V,
                writer: Option<&mut S>,
            ) -> Result<()>
            where
                S: StoredFieldsWriter,
                V: StoredFieldVisitor,
            {
                match self {
                    $( Self::$Variant(inner) => inner.document_with_visitor(doc_id, visitor, writer), )+
                }
            }

            fn document_with_fields(
                &mut self,
                doc_id: i32,
                fields_to_load: &HashSet<String>,
            ) -> Result<Document> {
                match self {
                    $( Self::$Variant(inner) => inner.document_with_fields(doc_id, fields_to_load), )+
                }
            }
        }
    };
}
either_stored_fields!(
    pub StoredFieldsEnum2 { A: A, B: B}
);

impl<A, B> RawStoredFieldsReader for StoredFieldsEnum2<A, B> {
  type IndexInput = DummyIndexInput;
}
