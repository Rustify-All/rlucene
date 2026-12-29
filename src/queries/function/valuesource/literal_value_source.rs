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
use crate::core::index::BytesRef;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::docvalues::str_doc_values::StrDocValues;
use crate::queries::function::function_values::FloatRange;
use crate::queries::function::function_values::{FunctionValues, ValueFiller};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Passes the literal through as a string regardless of its original type.
/// The Rust source accepts the literal in string form.
#[derive(Clone, Debug, Eq)]
pub struct LiteralValueSource {
  string: Arc<str>,
  bytes_ref: Arc<BytesRef<Vec<u8>>>,
}

impl LiteralValueSource {
  pub fn new<S: Into<Arc<str>>>(string: S) -> Self {
    let string = string.into();
    let bytes_ref = Arc::new(BytesRef::from_string(&string));
    Self { string, bytes_ref }
  }

  /// Returns the literal value.
  pub fn get_value(&self) -> &str {
    &self.string
  }
}

impl ValueSource for LiteralValueSource {
  type Values<LR: LeafReader> = LiteralValues;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    Ok(LiteralValues(self.clone()))
  }

  fn description(&self) -> String {
    format!("literal({})", self.string)
  }
}

pub struct LiteralValues(LiteralValueSource);

impl StrDocValues for LiteralValues {
  fn str_val(values: &mut Self, _doc: i32) -> Result<Option<String>> {
    Ok(Some(values.0.string.to_string()))
  }
}

impl FunctionValues for LiteralValues {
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

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    StrDocValues::str_val(self, doc)
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<String>> {
    if self.exists(doc)? {
      self.str_val(doc)
    } else {
      Ok(None)
    }
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    self.exists(doc)
  }

  fn bytes_val(&mut self, _doc: i32, target: &mut BytesRefBuilder<Vec<u8>>) -> Result<bool> {
    target.copy_bytes_from_ref(self.0.bytes_ref.as_ref())?;
    Ok(true)
  }

  fn to_string(&mut self, _doc: i32) -> Result<String> {
    Ok(self.0.string.to_string())
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    StrDocValues::get_value_filler(self)
  }
}

impl PartialEq for LiteralValueSource {
  fn eq(&self, other: &Self) -> bool {
    self.string == other.string
  }
}

impl Hash for LiteralValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.string.hash(state);
  }
}

impl Display for LiteralValueSource {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
