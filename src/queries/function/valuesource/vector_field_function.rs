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
use crate::core::index::knn_vector_values::KnnVectorValues;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::vector_encoding::VectorEncoding;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::ValueSource;

/// Retrieves function values for KNN vector fields using a forward-only
/// vector iterator.
pub struct VectorFieldFunction<S, V: KnnVectorValues> {
  value_source: S,
  last_doc_id: i32,
  pub(super) vectors: Option<(V, V::DocIndexIterator)>,
}

impl<S, V: KnnVectorValues> VectorFieldFunction<S, V> {
  pub(super) fn new(value_source: S, values: Option<V>) -> Result<Self> {
    let vectors = match values {
      Some(values) => {
        let iterator = values.iterator()?;
        Some((values, iterator))
      },
      None => None,
    };
    Ok(Self {
      value_source,
      last_doc_id: 0,
      vectors,
    })
  }

  fn get_vector_iterator(&mut self) -> Option<&mut V::DocIndexIterator> {
    self.vectors.as_mut().map(|(_, iterator)| iterator)
  }

  pub(super) fn to_string(values: &mut Self, doc: i32) -> Result<String>
  where
    S: ValueSource,
    Self: FunctionValues,
  {
    Ok(format!(
      "{}{}",
      values.value_source.description(),
      values.str_val(doc)?.as_deref().unwrap_or("null")
    ))
  }

  pub(super) fn exists(&mut self, doc: i32) -> Result<bool> {
    if doc < self.last_doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "docs were sent out-of-order: lastDocID={} vs docID={doc}",
        self.last_doc_id
      )));
    }
    self.last_doc_id = doc;
    let Some(iterator) = self.get_vector_iterator() else {
      return Ok(false);
    };
    let mut cur_doc_id = iterator.doc_id();
    if doc > cur_doc_id {
      cur_doc_id = iterator.advance(doc)?;
    }
    Ok(doc == cur_doc_id)
  }
}

/// Checks the field's vector encoding. A missing field is allowed.
///
/// Returns an illegal state error if the field exists and either has no
/// indexed vectors or uses a vector encoding different from `expected`.
/// This internal API is experimental.
pub(super) fn check_field<LR: LeafReader>(
  reader: &LR,
  field: &str,
  expected: VectorEncoding,
) -> Result<()> {
  if let Some(fi) = reader.get_field_infos()?.field_info_by_name(field)? {
    let actual = fi.has_vector_values().then(|| *fi.get_vector_encoding());
    if actual != Some(expected) {
      let actual = actual.map_or_else(|| "null".to_owned(), |encoding| encoding.to_string());
      return Err(LuceneError::illegal_state(format!(
        "Unexpected vector encoding ({actual}) for field {field}(expected={expected})"
      )));
    }
  }
  Ok(())
}
