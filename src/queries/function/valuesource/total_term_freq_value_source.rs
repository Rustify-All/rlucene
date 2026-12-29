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
use crate::queries::function::docvalues::long_doc_values::{LongDocValues, LongRange};
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Returns the sum of a term's frequencies across all documents.
///
/// This is an internal API.
#[derive(Clone, Debug)]
pub struct TotalTermFreqValueSource {
  field: Arc<str>,
  val: Arc<str>,
  term: Arc<Term>,
  values: Option<TotalTermFreqValues>,
}

impl TotalTermFreqValueSource {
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
      values: None,
    }
  }

  pub fn name(&self) -> &'static str {
    "totaltermfreq"
  }
}

impl ValueSource for TotalTermFreqValueSource {
  type Values<LR: LeafReader> = TotalTermFreqValues;

  fn description(&self) -> String {
    format!("{}({},{})", self.name(), self.field, self.val)
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    self
      .values
      .clone()
      .ok_or_else(|| LuceneError::illegal_state("createWeight must be called before getValues"))
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    let mut total_term_freq = 0;
    for reader_context in searcher.get_top_reader_context().leaves()? {
      let val = reader_context.reader().total_term_freq(&self.term)?;
      debug_assert_ne!(val, -1);
      total_term_freq += val;
    }
    self.values = Some(TotalTermFreqValues {
      ttf: total_term_freq,
      description: self.description().into(),
    });
    Ok(())
  }
}

impl PartialEq for TotalTermFreqValueSource {
  fn eq(&self, other: &Self) -> bool {
    self.term == other.term
  }
}

impl Eq for TotalTermFreqValueSource {}

impl Hash for TotalTermFreqValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.term.hash(state)
  }
}

impl Display for TotalTermFreqValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

/// The two total term frequency sources return the same constant LongDocValues.
#[derive(Clone, Debug)]
pub struct TotalTermFreqValues {
  pub(super) ttf: i64,
  pub(super) description: Arc<str>,
}

impl LongDocValues for TotalTermFreqValues {
  fn long_val(values: &mut Self, _doc: i32) -> Result<i64> {
    Ok(values.ttf)
  }
}

impl FunctionValues for TotalTermFreqValues {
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

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(self.long_val(doc)?.to_string()))
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<i64>> {
    if self.exists(doc)? {
      Ok(Some(self.long_val(doc)?))
    } else {
      Ok(None)
    }
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    let value = self.str_val(doc)?;
    Ok(format!(
      "{}={}",
      self.description,
      value.as_deref().unwrap_or("null")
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
