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
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::doc_values::{DocValues, Sorted, SortedDocValuesWithEmpty};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::mutable::mutable_value_str::MutableValueStr;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::{ValueSourceMatcher, ValueSourceScorer};

/// Base implementation of [`FunctionValues`] backed by a sorted term dictionary
/// and per-document ordinals.
///
/// This API is for internal use.
pub struct DocTermsIndexDocValues<S, D> {
  terms_index: D,
  vs: S,
  last_doc_id: i32,
}

impl<S, D: SortedDocValues> DocTermsIndexDocValues<S, SortedDocValuesWithEmpty<D>> {
  pub fn from_context<LR: LeafReader<SortedDocValues = D>>(
    vs: S,
    context: &LeafReaderContext<LR>,
    field: &str,
  ) -> Result<Self> {
    Ok(Self::new(vs, open(context, field)?))
  }
}

impl<S, D: SortedDocValues> DocTermsIndexDocValues<S, D> {
  pub fn new(vs: S, terms_index: D) -> Self {
    Self {
      vs,
      terms_index,
      last_doc_id: 0,
    }
  }

  fn get_ord_for_doc(&mut self, doc: i32) -> Result<i32> {
    if doc < self.last_doc_id {
      return Err(LuceneError::illegal_argument(format!(
        "docs were sent out-of-order: lastDocID={} vs docID={doc}",
        self.last_doc_id
      )));
    }
    self.last_doc_id = doc;
    let mut cur_doc_id = self.terms_index.doc_id();
    if doc > cur_doc_id {
      cur_doc_id = self.terms_index.advance(doc)?;
    }
    if doc == cur_doc_id {
      self.terms_index.ord_value()
    } else {
      Ok(-1)
    }
  }

  // Both BytesRefFieldSource and SortedSetFieldSource use the readable value as their term.
  fn to_term(readable_value: &str) -> BytesRef<Vec<u8>> {
    BytesRef::from_string(readable_value)
  }

  pub(in crate::queries::function) fn ord_range(
    &mut self,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<(i32, i32)> {
    // TODO: Are lower_val and upper_val already in indexed form?
    let lower_val = lower_val.map(Self::to_term);
    let upper_val = upper_val.map(Self::to_term);

    let mut lower = i32::MIN;
    if let Some(term) = lower_val {
      lower = self.terms_index.lookup_term(&term)?;
      if lower < 0 {
        // The insertion point is -lower - 1, including when the result is i32::MIN.
        lower = !lower;
      } else if !include_lower {
        lower += 1;
      }
    }
    let mut upper = i32::MAX;
    if let Some(term) = upper_val {
      upper = self.terms_index.lookup_term(&term)?;
      if upper < 0 {
        upper = !upper - 1; // one before the insertion point
      } else if !include_upper {
        upper -= 1;
      }
    }
    Ok((lower, upper))
  }
}

impl<S: ValueSource, D: SortedDocValues> FunctionValues for DocTermsIndexDocValues<S, D> {
  type Object = String;
  type RangeScorer = ValueSourceScorer<Self, OrdRange>;

  fn exists(&mut self, doc: i32) -> Result<bool> {
    Ok(self.get_ord_for_doc(doc)? >= 0)
  }

  fn ord_val(&mut self, doc: i32) -> Result<i32> {
    self.get_ord_for_doc(doc)
  }

  fn num_ord(&self) -> Result<i32> {
    self.terms_index.get_value_count()
  }

  fn bytes_val(&mut self, doc: i32, target: &mut BytesRefBuilder<Vec<u8>>) -> Result<bool> {
    target.clear();
    if self.get_ord_for_doc(doc)? == -1 {
      return Ok(false);
    }
    let ord = self.terms_index.ord_value()?;
    target.copy_bytes_from_ref(&self.terms_index.lookup_ord(ord)?.as_bytes_ref())?;
    Ok(true)
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    if self.get_ord_for_doc(doc)? == -1 {
      return Ok(None);
    }
    let ord = self.terms_index.ord_value()?;
    let term = self.terms_index.lookup_ord(ord)?;
    Ok(Some(term.utf8_to_string()?.to_owned()))
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    self.exists(doc)
  }

  // Both field sources using these doc values return the string itself.
  fn object_val(&mut self, doc: i32) -> Result<Option<String>> {
    self.str_val(doc)
  }

  fn get_range_scorer<LR: LeafReader>(
    mut self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    let (lower, upper) = self.ord_range(lower_val, upper_val, include_lower, include_upper)?;
    ValueSourceScorer::new(reader_context, self, OrdRange(lower, upper), None)
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!(
      "{}={}",
      self.vs.description(),
      self.str_val(doc)?.as_deref().unwrap_or("null")
    ))
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    DocTermsIndexValueFiller {
      values: self,
      mval: MutableValueStr::default(),
    }
  }
}

struct DocTermsIndexValueFiller<'a, S, D> {
  values: &'a mut DocTermsIndexDocValues<S, D>,
  mval: MutableValueStr,
}

impl<S: ValueSource, D: SortedDocValues> ValueFiller for DocTermsIndexValueFiller<'_, S, D> {
  type Value = MutableValueStr;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    let ord = self.values.get_ord_for_doc(doc)?;
    self.mval.value.clear();
    self.mval.exists = ord >= 0;
    if self.mval.exists {
      self
        .mval
        .value
        .copy_bytes_from_ref(&self.values.terms_index.lookup_ord(ord)?.as_bytes_ref())?;
    }
    Ok(())
  }
}

// TODO: why?
fn open<LR: LeafReader>(context: &LeafReaderContext<LR>, field: &str) -> Result<Sorted<LR>> {
  DocValues::get_sorted(context.reader(), field).map_err(|cause| {
    if cause.is_io_error() {
      cause
    } else {
      // Include the field name when reporting a failure to build its term index.
      LuceneError::doc_terms_index(field, cause)
    }
  })
}

pub struct OrdRange(i32, i32);
impl<V: FunctionValues> ValueSourceMatcher<V> for OrdRange {
  fn matches(&mut self, values: &mut V, doc: i32) -> Result<bool> {
    if !values.exists(doc)? {
      return Ok(false);
    }
    let doc_val = values.ord_val(doc)? as f32;
    Ok(doc_val >= self.0 as f32 && doc_val <= self.1 as f32)
  }
}
