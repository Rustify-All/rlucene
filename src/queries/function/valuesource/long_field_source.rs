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
use crate::queries::function::docvalues::long_doc_values::LongDocValues;
use crate::queries::function::docvalues::long_doc_values::LongRange;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use crate::queries::function::valuesource::field_cache_source::FieldCacheSource;
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

/// Obtains long field values from [`LeafReader::get_numeric_doc_values`]
/// and makes them available as other numeric types, casting as needed.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct LongFieldSource {
  base: FieldCacheSource,
}

impl LongFieldSource {
  pub fn new<F: Into<Arc<str>>>(field: F) -> Self {
    Self {
      base: FieldCacheSource::new(field),
    }
  }

  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }

  pub fn external_to_long(&self, ext_val: &str) -> Result<i64> {
    Ok(ext_val.parse()?)
  }

  pub fn long_to_object(&self, val: i64) -> i64 {
    val
  }

  pub fn long_to_string(&self, val: i64) -> String {
    self.long_to_object(val).to_string()
  }

  pub fn get_sort_field(&self, reverse: bool) -> Result<SortField> {
    SortField::with_reverse(Some(self.get_field()), SortFieldType::Long, reverse)
  }
}

impl ValueSource for LongFieldSource {
  type Values<LR: LeafReader> = LongFieldValues<Self, Numeric<LR>>;

  fn description(&self) -> String {
    format!("long({})", self.get_field())
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let arr = self.get_numeric_doc_values(reader_context)?;
    Ok(LongFieldValues::new(self.clone(), arr))
  }
}

/// The [`LongDocValues`] returned by [`LongFieldSource::get_values`].
pub struct LongFieldValues<S, D> {
  vs: S,
  arr: D,
  last_doc_id: i32,
}

impl<S, D> LongFieldValues<S, D> {
  pub(super) fn new(vs: S, arr: D) -> Self {
    Self {
      vs,
      arr,
      last_doc_id: 0,
    }
  }
}

impl<S: ValueSource + AsRef<LongFieldSource>, D: NumericDocValues> LongDocValues
  for LongFieldValues<S, D>
{
  fn long_val(values: &mut Self, doc: i32) -> Result<i64> {
    if values.exists(doc)? {
      values.arr.long_value()
    } else {
      Ok(0)
    }
  }

  fn external_to_long(&self, ext_val: &str) -> Result<i64> {
    self.vs.as_ref().external_to_long(ext_val)
  }
}

impl<S: ValueSource + AsRef<LongFieldSource>, D: NumericDocValues> FunctionValues
  for LongFieldValues<S, D>
{
  type Object = i64;
  type RangeScorer = ValueSourceScorer<Self, LongRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.long_val(doc)? as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.long_val(doc)? as i16)
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    Ok(self.long_val(doc)? as f32)
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    Ok(self.long_val(doc)? as i32)
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    LongDocValues::long_val(self, doc)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    Ok(self.long_val(doc)? as f64)
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    Ok(self.long_val(doc)? != 0)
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

  fn object_val(&mut self, doc: i32) -> Result<Option<i64>> {
    if self.exists(doc)? {
      let value = self.long_val(doc)?;
      Ok(Some(self.vs.as_ref().long_to_object(value)))
    } else {
      Ok(None)
    }
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    if self.exists(doc)? {
      let value = self.long_val(doc)?;
      Ok(Some(self.vs.as_ref().long_to_string(value)))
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
    LongDocValues::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    LongDocValues::get_value_filler(self)
  }
}

impl LongFieldSource {
  fn get_numeric_doc_values<LR: LeafReader>(
    &self,
    reader_context: &LeafReaderContext<LR>,
  ) -> Result<Numeric<LR>> {
    DocValues::get_numeric(reader_context.reader(), self.get_field())
  }
}

impl AsRef<LongFieldSource> for LongFieldSource {
  fn as_ref(&self) -> &LongFieldSource {
    self
  }
}

impl Display for LongFieldSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
