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
use crate::core::index::doc_values::{DocValues, Numeric};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::docvalues::int_doc_values::IntDocValues;
use crate::queries::function::docvalues::int_doc_values::IntRange;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use crate::queries::function::valuesource::field_cache_source::FieldCacheSource;
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

/// Obtains int field values from [`LeafReader::get_numeric_doc_values`]
/// and makes them available as other numeric types, casting as needed.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct IntFieldSource {
  base: FieldCacheSource,
}

impl IntFieldSource {
  pub fn new<F: Into<Arc<str>>>(field: F) -> Self {
    Self {
      base: FieldCacheSource::new(field),
    }
  }

  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }

  pub fn get_sort_field(&self, reverse: bool) -> Result<SortField> {
    SortField::with_reverse(Some(self.get_field()), SortFieldType::Int, reverse)
  }
}

impl ValueSource for IntFieldSource {
  type Values<LR: LeafReader> = IntFieldValues<Self, Numeric<LR>>;

  fn description(&self) -> String {
    format!("int({})", self.get_field())
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let arr = self.get_numeric_doc_values(reader_context)?;
    Ok(IntFieldValues::new(self.clone(), arr))
  }
}

/// The [`IntDocValues`] returned by [`IntFieldSource::get_values`].
pub struct IntFieldValues<S, D> {
  vs: S,
  arr: D,
  last_doc_id: i32,
}

impl<S, D> IntFieldValues<S, D> {
  pub(super) fn new(vs: S, arr: D) -> Self {
    Self {
      vs,
      arr,
      last_doc_id: 0,
    }
  }
}

impl<S: ValueSource, D: NumericDocValues> IntDocValues for IntFieldValues<S, D> {
  fn int_val(values: &mut Self, doc: i32) -> Result<i32> {
    if values.exists(doc)? {
      Ok(values.arr.long_value()? as i32)
    } else {
      Ok(0)
    }
  }
}

impl<S: ValueSource, D: NumericDocValues> FunctionValues for IntFieldValues<S, D> {
  type Object = i32;
  type RangeScorer = ValueSourceScorer<Self, IntRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.int_val(doc)? as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.int_val(doc)? as i16)
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    Ok(self.int_val(doc)? as f32)
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    IntDocValues::int_val(self, doc)
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    Ok(self.int_val(doc)? as i64)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    Ok(self.int_val(doc)? as f64)
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(self.int_val(doc)?.to_string()))
  }

  fn exists(&mut self, doc: i32) -> Result<bool> {
    if doc < self.last_doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "docs were sent out-of-order: lastDocID={} vs docID={doc}",
        self.last_doc_id
      )));
    }
    self.last_doc_id = doc;
    let mut cur_doc_id = self.arr.doc_id();
    if doc > cur_doc_id {
      cur_doc_id = self.arr.advance(doc)?;
    }
    Ok(doc == cur_doc_id)
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<i32>> {
    if self.exists(doc)? {
      Ok(Some(self.int_val(doc)?))
    } else {
      Ok(None)
    }
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!(
      "{}={}",
      self.vs.description(),
      self.str_val(doc)?.as_deref().unwrap_or("null")
    ))
  }

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    IntDocValues::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    IntDocValues::get_value_filler(self)
  }
}

impl IntFieldSource {
  fn get_numeric_doc_values<LR: LeafReader>(
    &self,
    reader_context: &LeafReaderContext<LR>,
  ) -> Result<Numeric<LR>> {
    DocValues::get_numeric(reader_context.reader(), self.get_field())
  }
}

impl Display for IntFieldSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
