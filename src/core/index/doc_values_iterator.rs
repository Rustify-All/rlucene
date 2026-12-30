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
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};

pub trait DocValuesIterator: DocIdSetIterator {
  /// Advances to the requested document and returns whether it has a value.
  /// The target must be a valid document ID in `0..max_doc` and must not
  /// precede the current [`DocIdSetIterator::doc_id`].
  ///
  /// After a successful call, the current ID equals the target even if the
  /// result is `false`. The default implementation returns a not-implemented
  /// error. Concrete iterators supply the positioning logic.
  fn advance_exact(&mut self, _target: i32) -> Result<bool> {
    Err(LuceneError::not_implemented(""))
  }
}
impl<S> DocValuesIterator for &mut S
where
  S: DocValuesIterator,
{
  #[inline]
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    (**self).advance_exact(target)
  }
}
