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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::value_source::ValueSource;

/// The source and name shared by functions with a single argument.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct SingleFunction<S> {
  pub(super) source: S,
  name: &'static str,
}

impl<S: ValueSource> SingleFunction<S> {
  pub fn new(source: S, name: &'static str) -> Self {
    Self { source, name }
  }

  pub fn name(&self) -> &'static str {
    self.name
  }

  pub fn description(&self) -> String {
    format!("{}({})", self.name(), self.source.description())
  }

  pub fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &mut self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()> {
    self.source.create_weight(searcher)
  }
}
