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
use crate::core::index::doc_values::{DocValues, SortedSet};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sorted_set_selector::{
  SortedDocValuesWrap, SortedSetSelector, SortedSetSelectorType,
};
use crate::core::search::sorted_set_sort_field::SortedSetSortField;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::docvalues::doc_terms_index_doc_values::DocTermsIndexDocValues;
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::valuesource::field_cache_source::FieldCacheSource;
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

/// Retrieves function values for multi-valued string fields.
///
/// A sorted set contains multiple values for a field. [`SortedSetSelector`]
/// selects one value to represent the document.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SortedSetFieldSource {
  base: FieldCacheSource,
  selector: SortedSetSelectorType,
}

impl SortedSetFieldSource {
  pub fn new<F: Into<Arc<str>>>(field: F) -> Self {
    Self::with_selector(field, SortedSetSelectorType::Min)
  }

  pub fn with_selector<F: Into<Arc<str>>>(field: F, selector: SortedSetSelectorType) -> Self {
    Self {
      base: FieldCacheSource::new(field),
      selector,
    }
  }

  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }

  pub fn get_sort_field(&self, reverse: bool) -> Result<SortedSetSortField> {
    SortedSetSortField::with_selector(self.get_field(), reverse, self.selector)
  }
}

impl ValueSource for SortedSetFieldSource {
  type Values<LR: LeafReader> = DocTermsIndexDocValues<Self, SortedDocValuesWrap<SortedSet<LR>>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let sorted_set = DocValues::get_sorted_set(reader_context.reader(), self.get_field())?;
    let view = SortedSetSelector::wrap(sorted_set, self.selector)?;
    Ok(DocTermsIndexDocValues::new(self.clone(), view))
  }

  fn description(&self) -> String {
    let selector = match self.selector {
      SortedSetSelectorType::Min => "MIN",
      SortedSetSelectorType::Max => "MAX",
      SortedSetSelectorType::MiddleMin => "MIDDLE_MIN",
      SortedSetSelectorType::MiddleMax => "MIDDLE_MAX",
    };
    format!("sortedset({},selector={selector})", self.get_field())
  }
}

impl Display for SortedSetFieldSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
