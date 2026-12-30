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
use crate::core::search::index_searcher::{IndexSearcher, IndexSearcherBase};
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::Result;

#[allow(dead_code)] // for quick search
struct TestBooleanRewrites;

#[derive(Default)]
pub(crate) struct NoRewriteIndexSearcher;

impl<IRC> IndexSearcherBase<IRC> for NoRewriteIndexSearcher
where
  IRC: IndexReaderContext + 'static,
{
  fn rewrite<SIM>(&self, _searcher: &IndexSearcher<IRC, SIM>, original: Query) -> Result<Query>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    // Return the original query so the comparison searcher skips its normal rewrite loop.
    Ok(original)
  }
}
