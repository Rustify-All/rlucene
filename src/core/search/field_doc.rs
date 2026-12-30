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
use crate::core::search::field_comparator::FieldComparatorValue;
use crate::core::search::score_doc::{ScoreDoc, ScoreDocLike};
use std::fmt;

pub type FieldsValue = FieldComparatorValue;
/// A [`ScoreDoc`] together with the values used to sort the document.
///
/// When sorting by `"a"`, `"b"` and `"c"`, [`Self::fields`] contains the
/// document's values for those three fields in that order. Each
/// [`FieldComparatorValue`] variant reflects the corresponding field type.
///
/// See also [`TopFieldDocs`](crate::core::search::top_field_docs::TopFieldDocs).
#[derive(Clone, Default, Debug)]
pub struct FieldDoc {
  pub base: ScoreDoc,
  /// Sort values in the order specified by [`Sort`](crate::core::search::sort::Sort).
  /// [`IndexSearcher::search_with_sort`](crate::core::search::index_searcher::IndexSearcher::search_with_sort)
  /// uses the corresponding comparator’s slot value for each field, with
  /// `FieldComparatorValue::Missing` for an absent value.
  pub fields: Vec<FieldsValue>,
}

impl FieldDoc {
  /// Creates a hit with no sort values.
  pub fn new(doc: i32, score: f32) -> Self {
    Self {
      base: ScoreDoc::new(doc, score),
      fields: Vec::new(),
    }
  }

  /// Creates a hit with the supplied sort values.
  pub fn with_fields<I>(doc: i32, score: f32, fields: I) -> Self
  where
    I: IntoIterator<Item = FieldsValue>,
  {
    let fields = fields.into_iter().collect::<Vec<FieldsValue>>();
    Self {
      base: ScoreDoc::new(doc, score),
      fields,
    }
  }

  /// Creates a hit with the supplied sort values and shard index.
  pub fn with_fields_and_shard_index<I>(doc: i32, score: f32, fields: I, shard_index: i32) -> Self
  where
    I: IntoIterator<Item = FieldsValue>,
  {
    let fields = fields.into_iter().collect::<Vec<FieldsValue>>();
    Self {
      base: ScoreDoc::with_shard_index(doc, score, shard_index),
      fields,
    }
  }
}
impl ScoreDocLike for FieldDoc {
  fn doc(&self) -> i32 {
    self.base.doc
  }

  fn score(&self) -> f32 {
    self.base.score
  }

  fn shard_index(&self) -> i32 {
    self.base.shard_index
  }

  fn set_shard_index(&mut self, shard_index: i32) {
    self.base.shard_index = shard_index;
  }

  fn set_score(&mut self, score: f32) {
    self.base.score = score;
  }
}

impl fmt::Display for FieldDoc {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    // The base already prints the document and score. Append the sort fields for diagnostics.
    write!(f, "{} fields=[", self.base)?;
    for (index, value) in self.fields.iter().enumerate() {
      if index > 0 {
        write!(f, ", ")?;
      }
      match value {
        FieldComparatorValue::Missing => write!(f, "null")?,
        FieldComparatorValue::Double(value) => write!(f, "{value}")?,
        FieldComparatorValue::Float(value) => write!(f, "{value}")?,
        FieldComparatorValue::Int(value) => write!(f, "{value}")?,
        FieldComparatorValue::Long(value) => write!(f, "{value}")?,
        FieldComparatorValue::TermVal(value) => write!(f, "{value}")?,
      }
    }
    write!(f, "]")
  }
}
