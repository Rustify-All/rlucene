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
use crate::core::search::lru_query_cache::LRUQueryCache;
use crate::core::search::query::QueryWeight;
use crate::core::search::query_caching_policy::QueryCachingPolicyEnum;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// A cache for queries.
pub trait QueryCache<
  IRC,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  /// Wraps `weight` so eligible leaves can reuse matching document sets according
  /// to `policy`. Cached sets preserve matches only. Use this wrapper with a
  /// [score mode](crate::core::search::collector::Collector::score_mode) that does
  /// not require scores.
  fn do_cache(
    &self,
    weight: QueryWeight<IRC, SIM>,
    policy: Arc<QueryCachingPolicyEnum>,
  ) -> Result<QueryWeight<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static;
}
pub type BoxQueryCache<
  IRC,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = Box<dyn QueryCache<IRC, SIM> + Send + Sync>;
pub enum QueryCacheEnum<
  IRC,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: Similarity,
{
  Lru(Arc<LRUQueryCache>),
  Custom(BoxQueryCache<IRC, SIM>),
}
impl<IRC, SIM> QueryCacheEnum<IRC, SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  pub fn custom<QC>(cache: QC) -> Self
  where
    QC: QueryCache<IRC, SIM> + Send + Sync + 'static,
  {
    Self::Custom(Box::new(cache))
  }
}
impl<IRC, SIM> QueryCache<IRC, SIM> for QueryCacheEnum<IRC, SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  fn do_cache(
    &self,
    weight: QueryWeight<IRC, SIM>,
    policy: Arc<QueryCachingPolicyEnum>,
  ) -> Result<QueryWeight<IRC, SIM>>
  where
    IRC: IndexReaderContext + 'static,
  {
    match self {
      QueryCacheEnum::Lru(cache) => cache.do_cache(weight, policy),
      QueryCacheEnum::Custom(cache) => cache.do_cache(weight, policy),
    }
  }
}

impl<IRC, SIM> From<Arc<LRUQueryCache>> for QueryCacheEnum<IRC, SIM>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  fn from(v: Arc<LRUQueryCache>) -> Self {
    QueryCacheEnum::Lru(v)
  }
}
