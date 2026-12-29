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
use crate::core::search::query::{IntoQuery, Query};
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use crate::join::ScoreMode;
use crate::join::doc_values_terms_collector::DocValuesTermsCollector;
use crate::join::generic_terms_collector::{
  CollectorVisitor, GenericTermsCollector, create_collector_mv, create_collector_sv,
};
use crate::join::terms_including_score_query::TermsIncludingScoreQuery;
use crate::join::terms_query::{JoinTerms, TermsQuery};
use std::sync::Arc;

/// Utility for query time joining.
pub struct JoinUtil;

impl JoinUtil {
  /// Joins the terms in `from_field` from documents matching `from_query` to `to_field`.
  /// Execute the returned query with an [`IndexSearcher`] to retrieve documents with matching terms.
  ///
  /// Set `multiple_values_per_document` to true when a document relates to more than one document.
  /// In that case only the first encountered join value maps its score to the target document,
  /// even when another value yields a higher score. [`ScoreMode::None`] computes no scores.
  ///
  /// All unique join values are kept in memory. Scoring requires an additional float per unique
  /// join value, and [`ScoreMode::Avg`] also requires an integer per unique join value.
  pub fn create_join_query<Q, IRC, SIM>(
    from_field: &str,
    multiple_values_per_document: bool,
    to_field: &str,
    from_query: Q,
    from_searcher: &IndexSearcher<IRC, SIM>,
    score_mode: ScoreMode,
  ) -> Result<Query>
  where
    Q: IntoQuery,
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let join = CreateJoinQuery {
      multiple_values_per_document,
      to_field,
      from_query: from_query.into_query(),
      from_field,
      from_searcher,
      score_mode,
    };
    if multiple_values_per_document {
      let mv_function = DocValuesTermsCollector::sorted_set_doc_values(from_field);
      create_collector_mv(mv_function, score_mode, join)
    } else {
      let sv_function = DocValuesTermsCollector::sorted_doc_values(from_field);
      create_collector_sv(sv_function, score_mode, join)
    }
  }

  fn create_join_query_with_collector<IRC, SIM, C>(
    multiple_values_per_document: bool,
    to_field: &str,
    from_query: Query,
    from_field: &str,
    from_searcher: &IndexSearcher<IRC, SIM>,
    score_mode: ScoreMode,
    mut collector: C,
  ) -> Result<Query>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
    C: GenericTermsCollector,
  {
    from_searcher.search_with_collector(from_query.clone(), &mut collector)?;
    match score_mode {
      ScoreMode::None => {
        let (hash, pool, _) = collector.get_collected_terms();
        let id = from_searcher.get_top_reader_context().base().id().clone();
        Ok(
          TermsQuery::new(
            to_field.to_owned(),
            Arc::new(JoinTerms::new(hash, pool)?),
            from_field.to_owned(),
            Box::new(from_query),
            id,
          )?
          .into_query(),
        )
      },
      ScoreMode::Total | ScoreMode::Max | ScoreMode::Min | ScoreMode::Avg => {
        let (hash, pool, scores) = collector.get_collected_terms();
        let scores = C::get_scores_per_term(scores)?;
        let id = from_searcher.get_top_reader_context().base().id().clone();
        Ok(
          TermsIncludingScoreQuery::new(
            score_mode,
            to_field.to_owned(),
            multiple_values_per_document,
            Arc::new(JoinTerms::new(hash, pool)?),
            scores,
            from_field.to_owned(),
            Box::new(from_query),
            id,
          )?
          .into_query(),
        )
      },
    }
  }
}

struct CreateJoinQuery<'a, IRC: 'static, SIM: Similarity> {
  multiple_values_per_document: bool,
  to_field: &'a str,
  from_query: Query,
  from_field: &'a str,
  from_searcher: &'a IndexSearcher<IRC, SIM>,
  score_mode: ScoreMode,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> CollectorVisitor
  for CreateJoinQuery<'_, IRC, SIM>
where
  IndexSearcher<IRC, SIM>: Sync,
{
  type Output = Query;

  fn visit<C: GenericTermsCollector>(self, collector: C) -> Result<Query> {
    JoinUtil::create_join_query_with_collector(
      self.multiple_values_per_document,
      self.to_field,
      self.from_query,
      self.from_field,
      self.from_searcher,
      self.score_mode,
      collector,
    )
  }
}
