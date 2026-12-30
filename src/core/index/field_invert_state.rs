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
use crate::core::index::field_info::FieldInfo;
use crate::core::index::index_options::IndexOptions;
use std::sync::Arc;

#[cfg_attr(test, derive(Clone))]
enum InvertedFieldName {
  Owned(String),
  Registered(Arc<FieldInfo>),
}

/// Tracks term statistics, positions and offsets while indexing a field in one
/// document. Similarity implementations use these statistics to compute norms.
#[cfg_attr(test, derive(Clone))]
pub struct FieldInvertState {
  index_created_version_major: i32,
  name: InvertedFieldName,
  index_options: IndexOptions,
  pub(crate) position: i32,
  pub(crate) length: i32,
  pub(crate) num_overlap: i32,
  pub(crate) offset: i32,
  pub(crate) max_term_frequency: i32,
  pub(crate) unique_term_count: i32,
  // Keep the previous start offset and position across successive values of this field.
  pub(crate) last_start_offset: i32,
  pub(crate) last_position: i32,
}
impl Default for FieldInvertState {
  fn default() -> Self {
    FieldInvertState {
      index_created_version_major: 6,
      name: InvertedFieldName::Owned(String::new()),
      index_options: IndexOptions::None,
      position: -1,
      length: 0,
      num_overlap: 0,
      offset: 0,
      max_term_frequency: 0,
      unique_term_count: 0,
      last_start_offset: 0,
      last_position: 0,
    }
  }
}

impl FieldInvertState {
  /// Creates state for a named field with zeroed counters and position zero.
  /// [`Self::reset`] sets the position to -1 before processing a new document.
  pub fn new<FName>(
    index_created_version_major: i32,
    name: FName,
    index_options: IndexOptions,
  ) -> Self
  where
    FName: Into<String>,
  {
    Self::with_name(
      index_created_version_major,
      InvertedFieldName::Owned(name.into()),
      index_options,
    )
  }

  pub(crate) fn from_field_info(
    index_created_version_major: i32,
    field_info: Arc<FieldInfo>,
  ) -> Self {
    let index_options = *field_info.get_index_options();
    Self::with_name(
      index_created_version_major,
      InvertedFieldName::Registered(field_info),
      index_options,
    )
  }

  fn with_name(
    index_created_version_major: i32,
    name: InvertedFieldName,
    index_options: IndexOptions,
  ) -> Self {
    FieldInvertState {
      index_created_version_major,
      name,
      index_options,
      position: 0,
      length: 0,
      num_overlap: 0,
      max_term_frequency: 0,
      unique_term_count: 0,
      offset: 0,
      last_start_offset: 0,
      last_position: 0,
    }
  }
  /// Creates state with explicit counters, position and offset. The previous start
  /// offset and previous position keep their initial values.
  #[allow(clippy::too_many_arguments)]
  pub fn with_states<FName>(
    index_created_version_major: i32,
    name: FName,
    index_options: IndexOptions,
    position: i32,
    length: i32,
    num_overlap: i32,
    offset: i32,
    max_term_frequency: i32,
    unique_term_count: i32,
  ) -> Self
  where
    FName: Into<String>,
  {
    let name = name.into();
    let mut state = Self::new(index_created_version_major, name, index_options);
    state.position = position;
    state.length = length;
    state.num_overlap = num_overlap;
    state.offset = offset;
    state.max_term_frequency = max_term_frequency;
    state.unique_term_count = unique_term_count;
    state
  }
  /// Starts a new document at position -1 with cleared counters and offsets. Keeps
  /// the field name, index options and index creation version.
  pub fn reset(&mut self) {
    self.position = -1;
    self.length = 0;
    self.num_overlap = 0;
    self.offset = 0;
    self.max_term_frequency = 0;
    self.unique_term_count = 0;
    self.last_start_offset = 0;
    self.last_position = 0;
  }
  // The indexing chain borrows the stream attributes as it processes each token.

  /// Returns the accumulated position, including any end increment and gaps applied so far.
  pub fn position(&self) -> i32 {
    self.position
  }
  /// Returns the accumulated field length used for norms. In the token-stream path
  /// each token contributes its term frequency, including overlapping tokens.
  pub fn get_length(&self) -> i32 {
    self.length
  }

  /// Replaces the accumulated field length.
  pub fn set_length(&mut self, length: i32) {
    self.length = length;
  }

  /// Returns the number of tokens with a zero position increment.
  pub fn num_overlap(&self) -> i32 {
    self.num_overlap
  }

  /// Sets the number of tokens with a zero position increment.
  pub fn set_num_overlap(&mut self, num_overlap: i32) {
    self.num_overlap = num_overlap;
  }

  /// Returns the accumulated offset base, including end offsets and any gaps already
  /// applied between field values.
  pub fn get_offset(&self) -> i32 {
    self.offset
  }

  /// Returns the largest term frequency recorded for this field in the current document.
  /// With frequencies enabled, “the quick brown fox jumps over the lazy dog” has a
  /// maximum of two because “the” occurs twice.
  pub fn get_max_term_frequency(&self) -> i32 {
    self.max_term_frequency
  }

  /// Return the number of unique terms encountered in this field.
  pub fn get_unique_term_count(&self) -> i32 {
    self.unique_term_count
  }

  /// Return the field's name.
  pub fn get_name(&self) -> &str {
    match &self.name {
      InvertedFieldName::Owned(name) => name,
      InvertedFieldName::Registered(field_info) => field_info.get_name(),
    }
  }

  /// Returns the stored major version of the index at creation. The default state
  /// uses 6, while the constructors preserve the supplied version.
  pub fn get_index_created_version_major(&self) -> i32 {
    self.index_created_version_major
  }

  /// Get the index options for this field.
  pub fn get_index_options(&self) -> IndexOptions {
    self.index_options
  }
}
