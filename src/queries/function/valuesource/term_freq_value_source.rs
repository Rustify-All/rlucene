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
use super::doc_freq_value_source::DocFreqValueSource;
use crate::core::index::BytesRef;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::terms::{Terms, TermsEnum2Type, TermsPosting, get_terms};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::docvalues::int_doc_values::{IntDocValues, IntRange};
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::sync::Arc;

/// Returns the frequency of the supplied term in each document using [`PostingsEnum::freq`].
///
/// If the term does not occur in the document, returns 0. If frequencies are omitted, returns 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TermFreqValueSource {
  pub(super) source: DocFreqValueSource,
}

impl TermFreqValueSource {
  pub fn new<F: Into<Arc<str>>, V: Into<Arc<str>>, I: Into<String>>(
    field: F,
    val: V,
    indexed_field: I,
    indexed_bytes: BytesRef<Vec<u8>>,
  ) -> Self {
    Self {
      source: DocFreqValueSource::new(field, val, indexed_field, indexed_bytes),
    }
  }

  pub fn name(&self) -> &'static str {
    "termfreq"
  }
}

impl ValueSource for TermFreqValueSource {
  type Values<LR: LeafReader> = TermFreqValues<LR::Terms>;

  fn description(&self) -> String {
    format!("{}({},{})", self.name(), self.source.field, self.source.val)
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let terms = get_terms(reader_context.reader(), self.source.term.field())?;
    let mut values = TermFreqValues {
      vs: self.clone(),
      terms,
      docs: None,
      at_doc: -1,
      last_doc_requested: -1,
    };
    values.reset()?;
    Ok(values)
  }
}

impl Display for TermFreqValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct TermFreqValues<T: Terms> {
  vs: TermFreqValueSource,
  terms: TermsEnum2Type<T>,
  docs: Option<TermsPosting<T>>,
  at_doc: i32,
  last_doc_requested: i32,
}

impl<T: Terms> TermFreqValues<T> {
  fn reset(&mut self) -> Result<()> {
    // The caller is expected to skip deleted documents. These postings are unfiltered.
    let mut terms_enum = self.terms.iterator()?;
    self.docs = if terms_enum.seek_exact(self.vs.source.term.bytes())? {
      Some(terms_enum.postings(None)?)
    } else {
      // None represents an empty postings list.
      None
    };
    self.at_doc = -1;
    Ok(())
  }
}

impl<T: Terms> IntDocValues for TermFreqValues<T> {
  fn int_val(values: &mut Self, doc: i32) -> Result<i32> {
    if doc < values.last_doc_requested {
      // Out-of-order access: reset.
      values.reset()?;
    }
    values.last_doc_requested = doc;

    let Some(docs) = &mut values.docs else {
      return Ok(0);
    };
    if values.at_doc < doc {
      values.at_doc = docs.advance(doc)?;
    }

    if values.at_doc > doc {
      // The term does not match this document. We reached the end or the
      // next document containing the term is after the requested one.
      return Ok(0);
    }

    // A match!
    docs.freq()
  }
}

impl<T: Terms> FunctionValues for TermFreqValues<T> {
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
