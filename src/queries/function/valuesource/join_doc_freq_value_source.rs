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
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::index::doc_values::{DocValues, Sorted};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::multi_terms::{self, MultiTermsType};
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::{
  EmptyTermsEnum, TermsEnum, TermsEnumWithUnsupportedSecondAttributes2,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::docvalues::int_doc_values::{IntDocValues, IntRange};
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};
use std::sync::Arc;

/// Uses a field value to find the document frequency in another field.
///
/// Available in Solr since 4.0.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct JoinDocFreqValueSource {
  base: FieldCacheSource,
  qfield: Arc<str>,
}

impl JoinDocFreqValueSource {
  pub const NAME: &'static str = "joindf";

  pub fn new<F: Into<Arc<str>>, Q: Into<Arc<str>>>(field: F, qfield: Q) -> Self {
    Self {
      base: FieldCacheSource::new(field),
      qfield: qfield.into(),
    }
  }

  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }
}

impl ValueSource for JoinDocFreqValueSource {
  type Values<LR: LeafReader> = JoinDocFreqValues<Sorted<LR>, LR::Terms>;

  fn description(&self) -> String {
    format!("{}({}:({}))", Self::NAME, self.get_field(), self.qfield)
  }

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let terms = DocValues::get_sorted(reader_context.reader(), self.get_field())?;
    let top = searcher.get_top_reader_context();
    let t = multi_terms::get_terms_from_context(top, &self.qfield)?;
    let terms_enum = match t {
      Some(t) => t.iterator()?,
      None => {
        TermsEnumWithUnsupportedSecondAttributes2::WithoutAttributes(multi_terms::IteratorType::<
          <IRC::LeafReader as LeafReader>::Terms,
        >::B(EmptyTermsEnum))
      },
    };
    Ok(JoinDocFreqValues {
      vs: self.clone(),
      terms,
      terms_enum,
      last_doc_id: -1,
    })
  }
}

impl Display for JoinDocFreqValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct JoinDocFreqValues<S, T: Terms> {
  vs: JoinDocFreqValueSource,
  terms: S,
  terms_enum: <MultiTermsType<T> as Terms>::TermsEnum,
  last_doc_id: i32,
}

impl<S: SortedDocValues, T: Terms> IntDocValues for JoinDocFreqValues<S, T> {
  fn int_val(values: &mut Self, doc: i32) -> Result<i32> {
    if doc < values.last_doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "docs were sent out-of-order: lastDocID={} vs docID={doc}",
        values.last_doc_id
      )));
    }
    values.last_doc_id = doc;
    let mut cur_doc_id = values.terms.doc_id();
    if doc > cur_doc_id {
      cur_doc_id = values.terms.advance(doc)?;
    }
    if doc == cur_doc_id {
      let ord = values.terms.ord_value()?;
      let term = values.terms.lookup_ord(ord)?;
      if values.terms_enum.seek_exact(&term.as_bytes_ref())? {
        return values.terms_enum.doc_freq();
      }
    }
    Ok(0)
  }
}

impl<S: SortedDocValues, T: Terms> FunctionValues for JoinDocFreqValues<S, T> {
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
