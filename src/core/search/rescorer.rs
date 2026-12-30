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
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::util::error::lucene_error::Result;

/// Re-scores the top N results of an original query. Typically, a low-cost
/// first pass searches the entire index and collects the top few hundred
/// hits. A more costly second pass then re-scores those hits.
///
/// The second pass can use a different query to refine relevance.
pub trait Rescorer {
  type TopDocs: TopDocsLike;

  /// Rescore the initial first-pass results.
  ///
  /// # Arguments
  ///
  /// * `searcher` – The searcher used to produce the first-pass results.
  /// * `first_pass_top_docs` – Hits from the first pass. They must come from
  ///   the supplied searcher so that the document IDs match.
  /// * `top_n` – How many re-scored hits to return.
  fn rescore<IRC, SIM, TD>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    first_pass_top_docs: &TD,
    top_n: usize,
  ) -> Result<Self::TopDocs>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    TD: TopDocsLike,
    IndexSearcher<IRC, SIM>: Sync;

  /// Explains the second-pass score for `doc_id` using the supplied searcher
  /// and the first-pass explanation for that document.
  fn explain<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    first_pass_explanation: Explanation,
    doc_id: i32,
  ) -> Result<Explanation>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync;
}
