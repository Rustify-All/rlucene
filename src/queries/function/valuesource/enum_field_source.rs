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
use super::field_cache_source::FieldCacheSource;
use crate::core::index::doc_values::{DocValues, Numeric};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::docvalues::int_doc_values::{IntDocValues, IntRange};
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

/// Obtains integer field values from [`LeafReader::get_numeric_doc_values`].
/// Numeric accessors cast the integer as needed. `str_val` returns its display name.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct EnumFieldSource {
  base: FieldCacheSource,
  enum_int_to_string_map: Arc<BTreeMap<i32, String>>,
  enum_string_to_int_map: Arc<BTreeMap<String, i32>>,
}

impl EnumFieldSource {
  const DEFAULT_VALUE: i32 = -1;

  pub fn new<F, I, S>(field: F, enum_int_to_string_map: I, enum_string_to_int_map: S) -> Self
  where
    F: Into<Arc<str>>,
    I: IntoIterator<Item = (i32, String)>,
    S: IntoIterator<Item = (String, i32)>,
  {
    Self {
      base: FieldCacheSource::new(field),
      enum_int_to_string_map: Arc::new(enum_int_to_string_map.into_iter().collect()),
      enum_string_to_int_map: Arc::new(enum_string_to_int_map.into_iter().collect()),
    }
  }

  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }

  fn try_parse_int(value_str: &str) -> Option<i32> {
    value_str.parse().ok()
  }

  fn int_value_to_string_value(&self, int_val: i32) -> String {
    if let Some(enum_string) = self.enum_int_to_string_map.get(&int_val) {
      return enum_string.clone();
    }
    // No matching enum name. Return the default value as a string.
    Self::DEFAULT_VALUE.to_string()
  }

  fn string_value_to_int_value(&self, string_val: Option<&str>) -> Option<i32> {
    let string_val = string_val?;
    if let Some(&enum_int) = self.enum_string_to_int_map.get(string_val) {
      // The string directly names an enum value.
      return Some(enum_int);
    }

    // No name matched. Try an integer, falling back to the default for non-integers.
    let int_value = Self::try_parse_int(string_val).unwrap_or(Self::DEFAULT_VALUE);
    if self.enum_int_to_string_map.contains_key(&int_value) {
      // A numeric string is valid only if the integer has a matching enum name.
      return Some(int_value);
    }
    Some(Self::DEFAULT_VALUE)
  }
}

impl ValueSource for EnumFieldSource {
  type Values<LR: LeafReader> = EnumFieldValues<Numeric<LR>>;

  fn description(&self) -> String {
    format!("enum({})", self.get_field())
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let arr = DocValues::get_numeric(reader_context.reader(), self.get_field())?;
    Ok(EnumFieldValues {
      vs: self.clone(),
      arr,
      last_doc_id: 0,
    })
  }
}

/// The [`IntDocValues`] returned by [`EnumFieldSource::get_values`].
pub struct EnumFieldValues<D> {
  vs: EnumFieldSource,
  arr: D,
  last_doc_id: i32,
}

impl<D: NumericDocValues> IntDocValues for EnumFieldValues<D> {
  fn int_val(values: &mut Self, doc: i32) -> Result<i32> {
    if values.exists(doc)? {
      Ok(values.arr.long_value()? as i32)
    } else {
      Ok(0)
    }
  }
}

impl<D: NumericDocValues> FunctionValues for EnumFieldValues<D> {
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
    let int_value = self.int_val(doc)?;
    Ok(Some(self.vs.int_value_to_string_value(int_value)))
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
    let lower = self.vs.string_value_to_int_value(lower_val);
    let upper = self.vs.string_value_to_int_value(upper_val);
    // Adjust the endpoints so the same comparison works for inclusive and exclusive bounds.
    let range = IntRange::new(lower, upper, include_lower, include_upper);
    ValueSourceScorer::new(reader_context, self, range, None)
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    IntDocValues::get_value_filler(self)
  }
}

impl Display for EnumFieldSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
