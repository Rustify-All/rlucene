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
use super::multi_value_source::MultiValueSource;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::function_values::{FloatRange, FunctionValues, LeafFunctionValues};
use crate::queries::function::value_source::{ValueSource, ValueSourceEnum};
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::fmt::{self, Display};

/// Combines individual value sources for the multi-valued methods of
/// [`FunctionValues`], such as [`FunctionValues::double_val_into`].
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct VectorValueSource {
  sources: Vec<ValueSourceEnum>,
}

impl VectorValueSource {
  // Lucene retains the name "vector" despite reservations about it.
  const NAME: &'static str = "vector";

  pub fn new<S: Into<Vec<ValueSourceEnum>>>(sources: S) -> Self {
    Self {
      sources: sources.into(),
    }
  }

  pub fn get_sources(&self) -> &[ValueSourceEnum] {
    &self.sources
  }

  pub fn name(&self) -> &'static str {
    Self::NAME
  }
}

impl MultiValueSource for VectorValueSource {
  fn dimension(&self) -> usize {
    self.sources.len()
  }
}

impl ValueSource for VectorValueSource {
  type Values<LR: LeafReader> = VectorValues<LeafFunctionValues<LR>>;

  fn get_values<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    reader_context: &LeafReaderContext<IRC::LeafReader>,
  ) -> Result<Self::Values<IRC::LeafReader>> {
    // Common (x, y) and (latitude, longitude) pairs follow the same path
    // as vectors with more dimensions.
    let mut vals_arr = Vec::with_capacity(self.sources.len());
    for source in &self.sources {
      vals_arr.push(source.get_values(searcher, reader_context)?);
    }
    Ok(VectorValues { vals_arr })
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    for source in &mut self.sources {
      source.create_weight(searcher)?;
    }
    Ok(())
  }

  fn description(&self) -> String {
    let mut sb = String::from(self.name());
    sb.push('(');
    for (i, source) in self.sources.iter().enumerate() {
      if i != 0 {
        sb.push(',');
      }
      sb.push_str(&source.to_string());
    }
    sb.push(')');
    sb
  }
}

impl Display for VectorValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}

pub struct VectorValues<V> {
  vals_arr: Vec<V>,
}

const SHORT_OUTPUT: &str = "output slice is shorter than the vector";

impl<V: FunctionValues> FunctionValues for VectorValues<V> {
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn byte_val_into(&mut self, doc: i32, vals: &mut [i8]) -> Result<()> {
    if vals.len() < self.vals_arr.len() {
      return Err(LuceneError::illegal_argument(SHORT_OUTPUT));
    }
    for (val, source) in vals.iter_mut().zip(&mut self.vals_arr) {
      *val = source.byte_val(doc)?;
    }
    Ok(())
  }

  fn short_val_into(&mut self, doc: i32, vals: &mut [i16]) -> Result<()> {
    if vals.len() < self.vals_arr.len() {
      return Err(LuceneError::illegal_argument(SHORT_OUTPUT));
    }
    for (val, source) in vals.iter_mut().zip(&mut self.vals_arr) {
      *val = source.short_val(doc)?;
    }
    Ok(())
  }

  fn float_val_into(&mut self, doc: i32, vals: &mut [f32]) -> Result<()> {
    if vals.len() < self.vals_arr.len() {
      return Err(LuceneError::illegal_argument(SHORT_OUTPUT));
    }
    for (val, source) in vals.iter_mut().zip(&mut self.vals_arr) {
      *val = source.float_val(doc)?;
    }
    Ok(())
  }

  fn int_val_into(&mut self, doc: i32, vals: &mut [i32]) -> Result<()> {
    if vals.len() < self.vals_arr.len() {
      return Err(LuceneError::illegal_argument(SHORT_OUTPUT));
    }
    for (val, source) in vals.iter_mut().zip(&mut self.vals_arr) {
      *val = source.int_val(doc)?;
    }
    Ok(())
  }

  fn long_val_into(&mut self, doc: i32, vals: &mut [i64]) -> Result<()> {
    if vals.len() < self.vals_arr.len() {
      return Err(LuceneError::illegal_argument(SHORT_OUTPUT));
    }
    for (val, source) in vals.iter_mut().zip(&mut self.vals_arr) {
      *val = source.long_val(doc)?;
    }
    Ok(())
  }

  fn double_val_into(&mut self, doc: i32, vals: &mut [f64]) -> Result<()> {
    if vals.len() < self.vals_arr.len() {
      return Err(LuceneError::illegal_argument(SHORT_OUTPUT));
    }
    for (val, source) in vals.iter_mut().zip(&mut self.vals_arr) {
      *val = source.double_val(doc)?;
    }
    Ok(())
  }

  fn str_val_into(&mut self, doc: i32, vals: &mut [Option<String>]) -> Result<()> {
    if vals.len() < self.vals_arr.len() {
      return Err(LuceneError::illegal_argument(SHORT_OUTPUT));
    }
    for (val, source) in vals.iter_mut().zip(&mut self.vals_arr) {
      *val = source.str_val(doc)?;
    }
    Ok(())
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    let mut sb = String::from(VectorValueSource::NAME);
    sb.push('(');
    for (i, vals) in self.vals_arr.iter_mut().enumerate() {
      if i != 0 {
        sb.push(',');
      }
      sb.push_str(&vals.to_string(doc)?);
    }
    sb.push(')');
    Ok(sb)
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    self.float_val(doc).map(Some)
  }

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
}
