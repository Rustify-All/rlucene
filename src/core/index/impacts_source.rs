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
use crate::core::index::impacts::Impacts;
use crate::core::util::error::lucene_error::Result;

/// Provides score bounds for upcoming documents. Refresh the bounds after
/// advancing, since the covered range may have changed.
pub trait ImpactsSource {
  /// Shallow-advance to `target`.
  ///
  /// This is cheaper than calling
  /// [`advance(target)`](crate::core::search::doc_id_set_iterator::DocIdSetIterator::advance)
  /// and allows further calls
  /// to [`get_impacts()`](ImpactsSource::get_impacts) to ignore doc IDs that
  /// are less than `target` in order to get more precise information
  /// about impacts.
  ///
  /// This method may not be called on targets that are less than the current
  /// [`doc_id()`](crate::core::search::doc_id_set_iterator::DocIdSetIterator::doc_id).
  /// After this method has been called,
  /// [`next_doc()`](crate::core::search::doc_id_set_iterator::DocIdSetIterator::next_doc)
  /// may not be called if the current doc ID is less than `target - 1`,
  /// and [`advance(target)`](crate::core::search::doc_id_set_iterator::DocIdSetIterator::advance)
  /// may not be called on targets that are less than `target`.
  fn advance_shallow(&mut self, target: i32) -> Result<()>;

  type Impacts<'a>: Impacts
  where
    Self: 'a;
  /// Returns bounds for documents starting at the greater of the current
  /// [`doc_id`](crate::core::search::doc_id_set_iterator::DocIdSetIterator::doc_id)
  /// and the last [`Self::advance_shallow`] target.
  ///
  /// Position the iterator or call [`Self::advance_shallow`] before requesting
  /// bounds. Advancing again may invalidate them.
  fn get_impacts(&self) -> Result<Self::Impacts<'_>>;
}
