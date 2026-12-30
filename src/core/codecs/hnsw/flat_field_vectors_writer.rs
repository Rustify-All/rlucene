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
use crate::core::codecs::knn_field_vectors_writer::KnnFieldVectorsWriter;
use crate::core::codecs::knn_field_vectors_writer::VectorInput;
use crate::core::index::docs_with_field_set::DocsWithFieldSet;
use crate::core::index::vector_buffer::{VectorBuffers, VectorElement};
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Buffers the vectors and tracks the document IDs for a single field.
pub trait FlatFieldVectorsWriter: KnnFieldVectorsWriter {
  /// Returns the vector buffers for the field. The default implementation
  /// returns an unsupported-operation error.
  fn get_vectors(&self) -> Result<VectorBuffers> {
    Err(LuceneError::unsupported_operation(""))
  }

  /// Borrows the set of document IDs that have a vector for this field.
  fn get_docs_with_field_set(&self) -> &DocsWithFieldSet;

  /// Indicates that this writer is done and no new vectors are allowed to be added.
  fn finish(&mut self) -> Result<()>;

  /// Returns true if the writer is done and no new vectors are allowed to be added.
  fn is_finished(&self) -> bool;

  /// Appends the vector for `doc_id` to the supplied typed buffer and
  /// records the document ID. Supply at most one vector per document, in
  /// increasing document order, before calling [`Self::finish`].
  fn flat_add_value<T: VectorElement, V: VectorInput + ?Sized>(
    &mut self,
    doc_id: i32,
    vector_value: &V,
    vector: &mut Vec<Box<[T]>>,
  ) -> Result<()>;
}
