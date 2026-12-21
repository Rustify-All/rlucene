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
use super::doc_freq_value_source::ConstIntDocValues;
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

/// Returns the value of [`IndexReader::num_docs`] for every document. This is the number of
/// documents excluding deletions.
#[derive(Clone, Debug, Default)]
pub struct NumDocsValueSource {
  num_docs: Option<i32>,
}

impl NumDocsValueSource {
  pub fn new() -> Self {
    Self::default()
  }

  pub fn name(&self) -> &'static str {
    "numdocs"
  }
}

impl ValueSource for NumDocsValueSource {
  type Values<LR: LeafReader> = ConstIntDocValues;

  fn description(&self) -> String {
    format!("{}()", self.name())
  }

  // The leaf context only retains maxDoc. Read numDocs lazily from the top-level
  // reader when preparing this weight, so deleted documents are excluded.
  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.num_docs = Some(searcher.get_index_reader().num_docs()?);
    Ok(())
  }

  fn get_values<LR: LeafReader>(
    &self,
    _reader_context: &LeafReaderContext<LR>,
  ) -> Result<Self::Values<LR>> {
    let num_docs = self
      .num_docs
      .ok_or_else(|| LuceneError::illegal_state("createWeight must be called before getValues"))?;
    Ok(ConstIntDocValues::new(num_docs, self))
  }
}

impl PartialEq for NumDocsValueSource {
  fn eq(&self, _other: &Self) -> bool {
    true
  }
}

impl Eq for NumDocsValueSource {}

impl Hash for NumDocsValueSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.name().hash(state)
  }
}

impl Display for NumDocsValueSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description())
  }
}
