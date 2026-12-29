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
use crate::core::index::BytesRefValue;
use crate::core::index::binary_doc_values::BinaryDocValues;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::doc_values::{Binary, DocValues, Sorted};
use crate::core::index::doc_values_type::DocValuesType;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::mutable::mutable_value_str::MutableValueStr;
use crate::queries::function::docvalues::doc_terms_index_doc_values::DocTermsIndexDocValues;
use crate::queries::function::function_values::FloatRange;
use crate::queries::function::function_values::{FunctionValues, ValueFiller, float_range_bounds};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::{ValueSourceMatcher, ValueSourceScorer};
use crate::queries::function::valuesource::field_cache_source::FieldCacheSource;
use std::fmt::{self, Display, Formatter};
use std::ops::{
  Bound::{Excluded, Included},
  RangeBounds,
};
use std::sync::Arc;

/// Retrieves [`FunctionValues`] for string fields.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct BytesRefFieldSource {
  base: FieldCacheSource,
}

impl BytesRefFieldSource {
  pub fn new<F: Into<Arc<str>>>(field: F) -> Self {
    Self {
      base: FieldCacheSource::new(field),
    }
  }

  pub fn get_field(&self) -> &str {
    self.base.get_field()
  }
}

impl ValueSource for BytesRefFieldSource {
  type Values<LR: LeafReader> = BytesRefFieldValues<Binary<LR>, Sorted<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    let field = self.get_field();
    let field_infos = reader_context.reader().get_field_infos()?;
    let field_info = field_infos.field_info_by_name(field)?;

    // Use binary values for binary fields and the sorted term index otherwise.
    // TODO: Do it cleaner?
    if field_info.is_some_and(|info| *info.get_doc_values_type() == DocValuesType::Binary) {
      let arr = DocValues::get_binary(reader_context.reader(), field)?;
      Ok(BytesRefFieldValues::Binary(BinaryFieldValues {
        vs: self.clone(),
        arr,
        last_doc_id: -1,
      }))
    } else {
      Ok(BytesRefFieldValues::Sorted(
        DocTermsIndexDocValues::from_context(self.clone(), reader_context, field)?,
      ))
    }
  }

  fn description(&self) -> String {
    self.base.description()
  }
}

impl Display for BytesRefFieldSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(self.get_field())
  }
}

/// Unpack once per reader, before visiting documents.
pub enum BytesRefFieldValues<B, S> {
  Binary(BinaryFieldValues<B>),
  Sorted(DocTermsIndexDocValues<BytesRefFieldSource, S>),
}

pub struct BinaryFieldValues<D> {
  vs: BytesRefFieldSource,
  arr: D,
  last_doc_id: i32,
}

impl<D: BinaryDocValues> FunctionValues for BinaryFieldValues<D> {
  type Object = String;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;
  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    FloatRange::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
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

  fn bytes_val(&mut self, doc: i32, target: &mut BytesRefBuilder<Vec<u8>>) -> Result<bool> {
    if !self.exists(doc)? {
      return Ok(false);
    }
    let value = self.arr.binary_value()?;
    if value.as_bytes().is_empty() {
      return Ok(false);
    }
    target.copy_bytes_from_ref(&value.as_bytes_ref())?;
    Ok(true)
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    let mut bytes = BytesRefBuilder::new();
    if self.bytes_val(doc, &mut bytes)? {
      Ok(Some(bytes.get_bytes_ref().utf8_to_string()?))
    } else {
      Ok(None)
    }
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<String>> {
    self.str_val(doc)
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    Ok(format!(
      "{}={}",
      self.vs.description(),
      self.str_val(doc)?.as_deref().unwrap_or("null")
    ))
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    BytesRefValueFiller {
      values: self,
      mval: MutableValueStr::default(),
    }
  }
}

struct BytesRefValueFiller<'a, V> {
  values: &'a mut V,
  mval: MutableValueStr,
}

impl<V: FunctionValues<Object = String>> ValueFiller for BytesRefValueFiller<'_, V> {
  type Value = MutableValueStr;

  fn get_value(&self) -> &Self::Value {
    &self.mval
  }

  fn fill_value(&mut self, doc: i32) -> Result<()> {
    self.mval.exists = self.values.exists(doc)?;
    self.mval.value.clear();
    self.values.bytes_val(doc, &mut self.mval.value)?;
    Ok(())
  }
}

impl<B: BinaryDocValues, S: SortedDocValues> FunctionValues for BytesRefFieldValues<B, S> {
  type Object = String;
  type RangeScorer = ValueSourceScorer<Self, BytesRefRange>;

  fn exists(&mut self, doc: i32) -> Result<bool> {
    match self {
      Self::Binary(values) => values.exists(doc),
      Self::Sorted(values) => values.exists(doc),
    }
  }

  fn ord_val(&mut self, doc: i32) -> Result<i32> {
    match self {
      Self::Binary(values) => values.ord_val(doc),
      Self::Sorted(values) => values.ord_val(doc),
    }
  }

  fn num_ord(&self) -> Result<i32> {
    match self {
      Self::Binary(values) => values.num_ord(),
      Self::Sorted(values) => values.num_ord(),
    }
  }

  fn bytes_val(&mut self, doc: i32, target: &mut BytesRefBuilder<Vec<u8>>) -> Result<bool> {
    match self {
      Self::Binary(values) => values.bytes_val(doc, target),
      Self::Sorted(values) => values.bytes_val(doc, target),
    }
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    match self {
      Self::Binary(values) => values.str_val(doc),
      Self::Sorted(values) => values.str_val(doc),
    }
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    match self {
      Self::Binary(values) => values.bool_val(doc),
      Self::Sorted(values) => values.bool_val(doc),
    }
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<String>> {
    self.str_val(doc)
  }

  fn get_range_scorer<R: LeafReader>(
    mut self,
    reader_context: &LeafReaderContext<R>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    let range = match &mut self {
      Self::Binary(_) => {
        let (lower, upper) = float_range_bounds(lower_val, upper_val)?;
        (
          if include_lower {
            Included(lower)
          } else {
            Excluded(lower)
          },
          if include_upper {
            Included(upper)
          } else {
            Excluded(upper)
          },
        )
      },
      Self::Sorted(values) => {
        let (lower, upper) =
          values.ord_range(lower_val, upper_val, include_lower, include_upper)?;
        (Included(lower as f32), Included(upper as f32))
      },
    };
    ValueSourceScorer::new(reader_context, self, BytesRefRange(range), None)
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    match self {
      Self::Binary(values) => values.to_string(doc),
      Self::Sorted(values) => values.to_string(doc),
    }
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    BytesRefValueFiller {
      values: self,
      mval: MutableValueStr::default(),
    }
  }
}

pub struct BytesRefRange((std::ops::Bound<f32>, std::ops::Bound<f32>));
impl<B: BinaryDocValues, S: SortedDocValues> ValueSourceMatcher<BytesRefFieldValues<B, S>>
  for BytesRefRange
{
  fn matches(&mut self, values: &mut BytesRefFieldValues<B, S>, doc: i32) -> Result<bool> {
    let value = match values {
      BytesRefFieldValues::Binary(values) => {
        if !values.exists(doc)? {
          return Ok(false);
        }
        values.float_val(doc)?
      },
      BytesRefFieldValues::Sorted(values) => {
        if !values.exists(doc)? {
          return Ok(false);
        }
        values.ord_val(doc)? as f32
      },
    };
    Ok(self.0.contains(&value))
  }
}
