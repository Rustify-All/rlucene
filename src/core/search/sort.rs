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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::{SortField, SortFiledBase};
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt;
use std::fmt::Display;
use std::hash::Hash;
/// Orders hits by a sequence of sort criteria. [`Sort::new`] supplies a single
/// score criterion. Use [`Sort::with_fields`] to specify one or more fields.
#[derive(Clone)]
pub struct Sort {
  // Sort criteria in priority order.
  pub(crate) fields: Vec<SortFieldEnum>,
}

impl Sort {
  /// Represents sorting by index order.
  pub fn get_index_order() -> Result<Self> {
    let sort_field = SortFieldEnum::Sorter(SortField::get_field_doc()?);
    Self::with_fields(vec![sort_field])
  }
  /// Returns the same score sort as [`Self::new`].
  pub fn get_relevance() -> Result<Self> {
    Self::new()
  }
  /// Returns true if the relevance score is needed to sort documents.
  pub fn needs_scores(&self) -> bool {
    for sort_field in &self.fields {
      if sort_field.needs_scores() {
        return true;
      }
    }
    false
  }
}

impl Sort {
  /// Sorts by decreasing score with document ID as the tie-breaker. This is the
  /// usual relevance order of [`IndexSearcher::search`](crate::core::search::index_searcher::IndexSearcher::search).
  /// An explicit field sort can add comparator overhead.
  pub fn new() -> Result<Self> {
    let sort_field = SortFieldEnum::Sorter(SortField::get_field_score()?);
    Self::with_fields(vec![sort_field])
  }

  /// Sets the sort to the given criteria in succession.
  ///
  /// The first [`SortField`] is checked first, but if it produces a tie, then
  /// the second [`SortField`] is used to break the tie, and so on. Finally,
  /// if there is still a tie after all [`SortField`]s are checked, the
  /// internal Lucene doc ID is used to break it.
  ///
  /// # Arguments
  /// - `fields`: Sort criteria in priority order, from an array, vector or iterator.
  ///   Use [`sort_fields!`](crate::sort_fields) to combine different sort field types.
  ///
  /// # Errors
  /// Returns an error if the provided collection is empty.
  pub fn with_fields<T, I>(fields: I) -> Result<Self>
  where
    T: Into<SortFieldEnum>,
    I: IntoIterator<Item = T>,
  {
    let fields: Vec<SortFieldEnum> = fields.into_iter().map(Into::into).collect();
    if fields.is_empty() {
      Err(LuceneError::illegal_argument(
        "There must be at least 1 sort field".to_string(),
      ))
    } else {
      Ok(Self { fields })
    }
  }

  /// Borrows the sort fields in order of precedence.
  pub fn get_sort(&self) -> &[SortFieldEnum] {
    &self.fields
  }
  pub fn take_sort(&mut self) -> Vec<SortFieldEnum> {
    std::mem::take(&mut self.fields)
  }

  /// Rewrites each criterion in order. Returns `Ok(None)` if none supplies a
  /// replacement. On the first replacement, copy the preceding criteria and
  /// build a new sort with the remaining original or rewritten fields.
  pub fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Self>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let mut rewritten_fields = None;
    for (i, field) in self.fields.iter().enumerate() {
      if let Some(rewritten_field) = field.rewrite(searcher)? {
        let fields = rewritten_fields.get_or_insert_with(|| {
          let mut fields = Vec::with_capacity(self.fields.len());
          fields.extend_from_slice(&self.fields[..i]);
          fields
        });
        fields.push(rewritten_field);
      } else if let Some(fields) = &mut rewritten_fields {
        fields.push(field.clone());
      }
    }

    if let Some(rewritten_fields) = rewritten_fields {
      Ok(Some(Self::with_fields(rewritten_fields)?))
    } else {
      Ok(None)
    }
  }
}

impl Display for Sort {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for (index, field) in self.fields.iter().enumerate() {
      if index != 0 {
        f.write_str(",")?;
      }
      write!(f, "{field}")?;
    }
    Ok(())
  }
}
impl PartialEq for Sort {
  /// Compares sort fields in order of precedence.
  fn eq(&self, other: &Self) -> bool {
    self.fields == other.fields
  }
}
impl Eq for Sort {}

impl Hash for Sort {
  /// Hashes the ordered sort criteria.
  fn hash<H>(&self, state: &mut H)
  where
    H: std::hash::Hasher,
  {
    self.fields.hash(state);
  }
}
