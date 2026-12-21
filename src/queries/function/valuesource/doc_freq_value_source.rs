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
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::{BytesRef, term::Term};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use crate::queries::function::docvalues::double_doc_values::{DoubleDocValues, DoubleRange};
use crate::queries::function::docvalues::int_doc_values::{IntDocValues, IntRange};
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Returns the number of documents containing the term.
#[derive(Clone, Debug)]
pub struct DocFreqValueSource {
  pub(super) field: Arc<str>,
  pub(super) val: Arc<str>,
  pub(super) term: Arc<Term>,
  doc_freq: Option<i32>,
}

impl DocFreqValueSource {
  pub fn new<F: Into<Arc<str>>, V: Into<Arc<str>>, I: Into<String>>(
    field: F,
    val: V,
    indexed_field: I,
    indexed_bytes: BytesRef<Vec<u8>>,
  ) -> Self {
    Self {
      field: field.into(),
      val: val.into(),
      term: Arc::new(Term::new(indexed_field, indexed_bytes)),
      doc_freq: None,
    }
  }

  pub fn name(&self) -> &'static str {
    "docfreq"
  }
}

impl ValueSource for DocFreqValueSource {
  type Values<LR: LeafReader> = ConstIntDocValues;

  fn description(&self) -> String {
    format!("{}({},{})", self.name(), self.field, self.val)
  }

  fn get_values<LR: LeafReader>(
    &self,
    _reader_context: &LeafReaderContext<LR>,
  ) -> Result<Self::Values<LR>> {
    let doc_freq = self
      .doc_freq
      .ok_or_else(|| LuceneError::illegal_state("createWeight must be called before getValues"))?;
    Ok(ConstIntDocValues::new(doc_freq, self))
  }

  // Cache the top-level statistic on the weight's private copy of this source.
  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.doc_freq = Some(searcher.get_index_reader().doc_freq(&self.term)?);
    Ok(())
  }
}

impl PartialEq for DocFreqValueSource {
  fn eq(&self, other: &Self) -> bool {
    self.term == other.term
  }
}

impl Eq for DocFreqValueSource {}

impl Hash for DocFreqValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.term.hash(state)
  }
}

impl Display for DocFreqValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

/// The constant integer values returned by document frequency and document counts.
pub struct ConstIntDocValues {
  ival: i32,
  fval: f32,
  dval: f64,
  lval: i64,
  sval: String,
  description: String,
}

impl ConstIntDocValues {
  pub(super) fn new(val: i32, parent: &impl ValueSource) -> Self {
    Self {
      ival: val,
      fval: val as f32,
      dval: f64::from(val),
      lval: i64::from(val),
      sval: val.to_string(),
      description: parent.description(),
    }
  }
}

impl IntDocValues for ConstIntDocValues {
  fn int_val(values: &mut Self, _doc: i32) -> Result<i32> {
    Ok(values.ival)
  }
}

impl FunctionValues for ConstIntDocValues {
  type Object = i32;
  type RangeScorer = ValueSourceScorer<Self, IntRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.int_val(doc)? as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.int_val(doc)? as i16)
  }

  fn float_val(&mut self, _doc: i32) -> Result<f32> {
    Ok(self.fval)
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    IntDocValues::int_val(self, doc)
  }

  fn long_val(&mut self, _doc: i32) -> Result<i64> {
    Ok(self.lval)
  }

  fn double_val(&mut self, _doc: i32) -> Result<f64> {
    Ok(self.dval)
  }

  fn str_val(&mut self, _doc: i32) -> Result<Option<String>> {
    Ok(Some(self.sval.clone()))
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<i32>> {
    Ok(Some(self.int_val(doc)?))
  }

  fn to_string(&mut self, _doc: i32) -> Result<String> {
    Ok(format!("{}={}", self.description, self.sval))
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

/// The constant double values returned by IDFValueSource.
pub struct ConstDoubleDocValues {
  ival: i32,
  fval: f32,
  dval: f64,
  lval: i64,
  sval: String,
  description: String,
}

impl ConstDoubleDocValues {
  pub(super) fn new(val: f64, parent: &impl ValueSource) -> Self {
    Self {
      ival: val as i32,
      fval: val as f32,
      dval: val,
      lval: val as i64,
      sval: format_java_float(val),
      description: parent.description(),
    }
  }
}

impl DoubleDocValues for ConstDoubleDocValues {
  fn double_val(values: &mut Self, _doc: i32) -> Result<f64> {
    Ok(values.dval)
  }
}

impl FunctionValues for ConstDoubleDocValues {
  type Object = f64;
  type RangeScorer = ValueSourceScorer<Self, DoubleRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.double_val(doc)? as i32 as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.double_val(doc)? as i32 as i16)
  }

  fn float_val(&mut self, _doc: i32) -> Result<f32> {
    Ok(self.fval)
  }

  fn int_val(&mut self, _doc: i32) -> Result<i32> {
    Ok(self.ival)
  }

  fn long_val(&mut self, _doc: i32) -> Result<i64> {
    Ok(self.lval)
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    Ok(self.double_val(doc)? != 0.0)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    DoubleDocValues::double_val(self, doc)
  }

  fn str_val(&mut self, _doc: i32) -> Result<Option<String>> {
    Ok(Some(self.sval.clone()))
  }

  fn object_val(&mut self, _doc: i32) -> Result<Option<f64>> {
    Ok(Some(self.dval))
  }

  fn to_string(&mut self, _doc: i32) -> Result<String> {
    Ok(format!("{}={}", self.description, self.sval))
  }

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    DoubleDocValues::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    DoubleDocValues::get_value_filler(self)
  }
}
