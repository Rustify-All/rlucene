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
use crate::core::index::doc_values::{DocValues, SortedNumeric};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::SortFieldType;
use crate::core::search::sorted_numeric_selector::{
  FilterNumericDocValuesImpl2, SelectedNumericDocValues, SortedNumericSelector,
  SortedNumericSelectorType, SortedNumericSelectorWrap,
};
use crate::core::search::sorted_numeric_sort_field::SortedNumericSortField;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::valuesource::double_field_source::{
  DoubleFieldSource, DoubleFieldValues,
};
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

/// Obtains double field values from [`LeafReader::get_sorted_numeric_doc_values`]
/// and uses [`SortedNumericSelector`] to provide a single-valued [`ValueSource`] view.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct MultiValuedDoubleFieldSource {
  base: DoubleFieldSource,
  selector: SortedNumericSelectorType,
}

impl MultiValuedDoubleFieldSource {
  pub fn new<F: Into<Arc<str>>>(field: F, selector: SortedNumericSelectorType) -> Self {
    Self {
      base: DoubleFieldSource::new(field),
      selector,
    }
  }

  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }

  pub fn get_sort_field(&self, reverse: bool) -> Result<SortedNumericSortField> {
    SortedNumericSortField::with_selector(
      self.get_field(),
      SortFieldType::Double,
      reverse,
      self.selector,
    )
  }
}

impl ValueSource for MultiValuedDoubleFieldSource {
  type Values<LR: LeafReader> = DoubleFieldValues<
    Self,
    FilterNumericDocValuesImpl2<SelectedNumericDocValues<SortedNumeric<LR>>>,
  >;

  fn description(&self) -> String {
    let selector = match self.selector {
      SortedNumericSelectorType::Min => "MIN",
      SortedNumericSelectorType::Max => "MAX",
    };
    format!("double({},{selector})", self.get_field())
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let arr = self.get_numeric_doc_values(reader_context)?;
    Ok(DoubleFieldValues::new(self.clone(), arr))
  }
}

impl MultiValuedDoubleFieldSource {
  fn get_numeric_doc_values<LR: LeafReader>(
    &self,
    reader_context: &LeafReaderContext<LR>,
  ) -> Result<FilterNumericDocValuesImpl2<SelectedNumericDocValues<SortedNumeric<LR>>>> {
    let sorted_dv = DocValues::get_sorted_numeric(reader_context.reader(), self.get_field())?;
    let SortedNumericSelectorWrap::Double(values) =
      SortedNumericSelector::wrap(sorted_dv, self.selector, SortFieldType::Double)?
    else {
      return Err(LuceneError::illegal_state(
        "unexpected selector for double field",
      ));
    };
    Ok(values)
  }
}

impl Display for MultiValuedDoubleFieldSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
