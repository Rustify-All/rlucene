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
use crate::core::index::float_vector_values::FloatVectorValues;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::{LRFloatVectorValues, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::abstract_vector_similarity_query::{
  AbstractVectorSimilarityQuery, AbstractVectorSimilarityQueryBase,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::knn::knn_collector_manager::KnnCollectorManager;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::top_docs::TopDocs;
use crate::core::util::HasIdentity;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::bits::Bits;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::vector_util::VectorUtil;
use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Search for all approximate float vectors above a similarity threshold.
#[derive(Clone, Debug)]
pub struct FloatVectorSimilarityQuery {
  base: AbstractVectorSimilarityQueryBase,
  target: Arc<Vec<f32>>,
  id: Identity,
  #[cfg(test)]
  pub has_vector_scorer: bool,
}

impl FloatVectorSimilarityQuery {
  /// Searches for all approximate float vectors above a similarity threshold.
  ///
  /// If a filter is applied, the search traverses as many nodes as the filter
  /// cost, and falls back to exact search if the approximate results are
  /// incomplete.
  ///
  /// # Arguments
  ///
  /// * `field` - a field that has been indexed as a [`KnnFloatVectorField`](crate::core::document::knn_float_vector_field::KnnFloatVectorField).
  /// * `target` - the target vector, as an owned vector, array, or borrowed slice.
  /// * `traversal_similarity` - lower similarity score for graph traversal.
  /// * `result_similarity` - higher similarity score for result collection.
  /// * `filter` - a filter applied before the vector search.
  ///
  /// # Errors
  ///
  /// Returns an error if `target` contains non-finite values, or if
  /// `traversal_similarity` is greater than `result_similarity`.
  pub fn with_traversal_similarity_and_filter<T, V>(
    field: T,
    target: V,
    traversal_similarity: f32,
    result_similarity: f32,
    filter: Option<Query>,
  ) -> Result<Self>
  where
    T: Into<String>,
    V: Into<Vec<f32>>,
  {
    let field = field.into();
    let target = target.into();
    VectorUtil::check_finite(target.as_ref())?;
    Ok(Self {
      base: AbstractVectorSimilarityQueryBase::new(
        field,
        traversal_similarity,
        result_similarity,
        filter,
      )?,
      target: Arc::new(target),
      id: Identity::new(),
      #[cfg(test)]
      has_vector_scorer: true,
    })
  }

  /// Searches for all approximate float vectors above a similarity threshold.
  ///
  /// # Arguments
  ///
  /// * `field` - a field that has been indexed as a [`KnnFloatVectorField`](crate::core::document::knn_float_vector_field::KnnFloatVectorField).
  /// * `target` - the target vector, as an owned vector, array, or borrowed slice.
  /// * `traversal_similarity` - lower similarity score for graph traversal.
  /// * `result_similarity` - higher similarity score for result collection.
  pub fn with_traversal_similarity<T, V>(
    field: T,
    target: V,
    traversal_similarity: f32,
    result_similarity: f32,
  ) -> Result<Self>
  where
    T: Into<String>,
    V: Into<Vec<f32>>,
  {
    Self::with_traversal_similarity_and_filter(
      field,
      target,
      traversal_similarity,
      result_similarity,
      None,
    )
  }

  /// Searches for all approximate float vectors above a similarity threshold.
  ///
  /// If a filter is applied, the search traverses as many nodes as the filter
  /// cost, and falls back to exact search if the approximate results are
  /// incomplete.
  ///
  /// # Arguments
  ///
  /// * `field` - a field that has been indexed as a [`KnnFloatVectorField`](crate::core::document::knn_float_vector_field::KnnFloatVectorField).
  /// * `target` - the target vector, as an owned vector, array, or borrowed slice.
  /// * `result_similarity` - similarity score for result collection.
  /// * `filter` - a filter applied before the vector search.
  pub fn with_filter<T, V>(
    field: T,
    target: V,
    result_similarity: f32,
    filter: Option<Query>,
  ) -> Result<Self>
  where
    T: Into<String>,
    V: Into<Vec<f32>>,
  {
    Self::with_traversal_similarity_and_filter(
      field,
      target,
      result_similarity,
      result_similarity,
      filter,
    )
  }

  /// Searches for all approximate float vectors above a similarity threshold.
  ///
  /// # Arguments
  ///
  /// * `field` - a field that has been indexed as a [`KnnFloatVectorField`](crate::core::document::knn_float_vector_field::KnnFloatVectorField).
  /// * `target` - the target vector, as an owned vector, array, or borrowed slice.
  /// * `result_similarity` - similarity score for result collection.
  pub fn new<T, V>(field: T, target: V, result_similarity: f32) -> Result<Self>
  where
    T: Into<String>,
    V: Into<Vec<f32>>,
  {
    Self::with_filter(field, target, result_similarity, None)
  }

  /// Returns a copy of the target query vector.
  pub fn get_target_copy(&self) -> Vec<f32> {
    self.target.as_ref().clone()
  }
}

impl PartialEq for FloatVectorSimilarityQuery {
  fn eq(&self, other: &Self) -> bool {
    CoreHelper::array_equals_f32(&self.target, &other.target) && self.base == other.base
  }
}

impl Eq for FloatVectorSimilarityQuery {}

impl Hash for FloatVectorSimilarityQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.base.hash(state);
    for &value in self.target.iter() {
      (BitUtil::float_to_int_bits(value) as u32).hash(state);
    }
  }
}

impl HasIdentity for FloatVectorSimilarityQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl QueryBase for FloatVectorSimilarityQuery {
  type Weight<IRC, SIM>
    = crate::core::search::abstract_vector_similarity_query::AbstractVectorSimilarityQueryWeight<
    Self,
    IRC,
    Arc<crate::core::index::query_timeout::QueryTimeoutEnum>,
    SIM,
  >
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, _field: &str) -> Result<String> {
    let target = self
      .target
      .first()
      .ok_or_else(|| LuceneError::array_index_out_of_bounds("target must not be empty"))?;
    let type_name = std::any::type_name::<Self>();
    let short_type_name = type_name
      .rsplit_once("::")
      .map_or(type_name, |(_, name)| name);
    Ok(format!(
      "{}[field={} target=[{}...] traversal_similarity={} result_similarity={} filter={}]",
      short_type_name,
      self.base.field,
      target,
      self.base.traversal_similarity,
      self.base.result_similarity,
      match &self.base.filter {
        Some(filter) => Cow::Owned(filter.to_string("")?),
        None => Cow::Borrowed("None"),
      }
    ))
  }

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
    Self: Sized,
  {
    AbstractVectorSimilarityQuery::create_weight(self, searcher, boost)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    let query = self.into();
    if visitor.accept_field(&self.base.field) {
      visitor.visit_leaf(query)?;
    }
    Ok(())
  }
}

impl AbstractVectorSimilarityQuery for FloatVectorSimilarityQuery {
  fn base(&self) -> &AbstractVectorSimilarityQueryBase {
    &self.base
  }

  type VectorScorer<LR>
    = <LRFloatVectorValues<LR> as FloatVectorValues>::VectorScorer
  where
    LR: LeafReader;

  fn create_vector_scorer<LR>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::VectorScorer<LR>>>
  where
    LR: LeafReader,
  {
    #[cfg(test)]
    {
      if !self.has_vector_scorer {
        return Err(LuceneError::unsupported_operation(""));
      }
    }
    let Some(vector_values) = context.reader().get_float_vector_values(&self.base.field)? else {
      return Ok(None);
    };
    vector_values.scorer(self.target.as_ref().as_slice())
  }

  fn approximate_search<LR, B, K>(
    &self,
    context: &LeafReaderContext<LR>,
    accept_docs: Option<B>,
    visit_limit: usize,
    knn_collector_manager: &K,
  ) -> Result<TopDocs<ScoreDoc>>
  where
    LR: LeafReader,
    B: Bits,
    K: KnnCollectorManager,
  {
    let mut collector = knn_collector_manager.new_collector(visit_limit, context)?;
    context.reader().search_nearest_vectors_f32(
      &self.base.field,
      self.target.as_ref().clone(),
      &mut collector,
      accept_docs,
    )?;
    collector.top_docs()
  }
}

impl crate::core::util::accountable::Accountable for FloatVectorSimilarityQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
