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
use super::total_term_freq_value_source::TotalTermFreqValues;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::terms::{Terms, get_terms};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::value_source::ValueSource;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Returns the number of tokens in a field, the sum of term frequencies
/// over all terms and documents.
///
/// This is an internal API.
#[derive(Clone, Debug)]
pub struct SumTotalTermFreqValueSource {
  indexed_field: Arc<str>,
  values: Option<TotalTermFreqValues>,
}

impl SumTotalTermFreqValueSource {
  pub fn new<I: Into<Arc<str>>>(indexed_field: I) -> Self {
    Self {
      indexed_field: indexed_field.into(),
      values: None,
    }
  }

  pub fn name(&self) -> &'static str {
    "sumtotaltermfreq"
  }
}

impl ValueSource for SumTotalTermFreqValueSource {
  type Values<LR: LeafReader> = TotalTermFreqValues;

  fn description(&self) -> String {
    format!("{}({})", self.name(), self.indexed_field)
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
    let mut sum_total_term_freq = 0;
    for reader_context in searcher.get_top_reader_context().leaves()? {
      let terms = get_terms(reader_context.reader(), &self.indexed_field)?;
      let v = terms.get_sum_total_term_freq()?;
      debug_assert_ne!(v, -1);
      sum_total_term_freq += v;
    }
    self.values = Some(TotalTermFreqValues {
      ttf: sum_total_term_freq,
      description: self.description().into(),
    });
    Ok(())
  }
}

impl PartialEq for SumTotalTermFreqValueSource {
  fn eq(&self, other: &Self) -> bool {
    self.indexed_field == other.indexed_field
  }
}

impl Eq for SumTotalTermFreqValueSource {}

impl Hash for SumTotalTermFreqValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.indexed_field.hash(state)
  }
}

impl Display for SumTotalTermFreqValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
