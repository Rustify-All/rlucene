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
use super::doc_freq_value_source::{ConstDoubleDocValues, DocFreqValueSource};
use crate::core::index::BytesRef;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::function::value_source::ValueSource;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Returns the inverse document frequency for every document.
///
/// The similarity configured for the field must be a TFIDFSimilarity.
#[derive(Clone, Debug)]
pub struct IDFValueSource {
  source: DocFreqValueSource,
  idf: Option<f32>,
}

impl IDFValueSource {
  pub fn new<F: Into<Arc<str>>, V: Into<Arc<str>>, I: Into<String>>(
    field: F,
    val: V,
    indexed_field: I,
    indexed_bytes: BytesRef<Vec<u8>>,
  ) -> Self {
    Self {
      source: DocFreqValueSource::new(field, val, indexed_field, indexed_bytes),
      idf: None,
    }
  }

  pub fn name(&self) -> &'static str {
    "idf"
  }
}

impl ValueSource for IDFValueSource {
  type Values<LR: LeafReader> = ConstDoubleDocValues;

  fn description(&self) -> String {
    format!("{}({},{})", self.name(), self.source.field, self.source.val)
  }

  fn get_values<LR: LeafReader>(
    &self,
    _reader_context: &LeafReaderContext<LR>,
  ) -> Result<Self::Values<LR>> {
    let idf = self.idf.ok_or_else(|| {
      LuceneError::unsupported_operation("requires a TFIDFSimilarity (such as ClassicSimilarity)")
    })?;
    Ok(ConstDoubleDocValues::new(f64::from(idf), self))
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    // Cache the statistic on this weight's copy of the source. As in getValues,
    // report an unsupported similarity only when values are requested.
    self.idf = if let Some(sim) = searcher.get_similarity().as_tfidf(&self.source.field) {
      let reader = searcher.get_index_reader();
      let doc_freq = reader.doc_freq(&self.source.term)?;
      Some(sim.idf(i64::from(doc_freq), i64::from(reader.max_doc()?)))
    } else {
      None
    };
    Ok(())
  }
}

impl PartialEq for IDFValueSource {
  fn eq(&self, other: &Self) -> bool {
    self.source == other.source
  }
}

impl Eq for IDFValueSource {}

impl Hash for IDFValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.source.hash(state)
  }
}

impl Display for IDFValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
