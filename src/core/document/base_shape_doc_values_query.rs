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
use crate::core::document::shape_doc_values::ShapeDocValuesBase;
use crate::core::document::shape_field::QueryRelation;
use crate::core::document::spatial_query::{QueryComponent2D, SpatialQueryBase, SpatialWeight};
use crate::core::index::binary_doc_values::BinaryDocValues;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::point_values::Relation;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::constant_score_scorer::{
  ConstantScoreScorer, ConstantScoreTwoPhaseScorer,
};
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryRef;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultBulkScorer, Weight};
use crate::core::util::error::lucene_error::{LuceneError, Result};

pub(super) fn validate_relation(query_relation: QueryRelation) -> Result<QueryRelation> {
  if query_relation == QueryRelation::Contains {
    return Err(LuceneError::illegal_argument(
      "ShapeDocValuesBoundingBoxQuery does not yet support CONTAINS queries",
    ));
  }
  Ok(query_relation)
}

/// Shared query logic for geographic and Cartesian shape doc values.
pub trait BaseShapeDocValuesQuery: SpatialQueryBase + Clone {
  type DocValues<'a>: ShapeDocValuesBase<&'a [u8]>;

  fn get_shape_doc_values<'a>(
    &self,
    binary_value: BytesRef<&'a [u8]>,
  ) -> Result<Self::DocValues<'a>>;

  fn get_scorer_supplier<R: LeafReader>(
    &self,
    reader: &R,
    score_mode: ScoreMode,
    boost: f32,
  ) -> Result<Option<ShapeDocValuesScorerSupplier<R::BinaryDocValues, Self>>> {
    let field = self.spatial_query().get_field();
    let Some(values) = reader.get_binary_doc_values(field)? else {
      return Ok(None);
    };
    if reader
      .get_field_infos()?
      .field_info_by_name(field)?
      .is_none()
    {
      // A leaf without field metadata supplies no scorer.
      return Ok(None);
    }
    let iterator = ShapeDocValuesTwoPhaseIterator {
      values,
      query: self.clone(),
    };
    Ok(Some(ShapeDocValuesScorerSupplier {
      iterator: Some(iterator),
      boost,
      score_mode,
    }))
  }

  /// Tests the shape against the query component. `Within` requires an
  /// inside result. `Intersects` also accepts a crossing result. `Disjoint`
  /// inverts the intersection test. Construction rejects `Contains`.
  fn r#match(&self, shape_doc_values: &mut Self::DocValues<'_>) -> Result<bool> {
    let query = self.spatial_query();
    let query_relation = query.get_query_relation();
    let result = self.matches_component(
      shape_doc_values,
      query_relation,
      query.query_component2d.as_ref(),
    )?;
    if query_relation == QueryRelation::Disjoint {
      return Ok(!result);
    }
    Ok(result)
  }

  /// Estimates the cost of checking a candidate document against the query geometry.
  fn match_cost(&self) -> f32 {
    // Assume 100 tessellation entries and 60 comparisons per entry.
    // TODO: Refine this estimate for shapes of different sizes.
    60.0 * 100.0
  }

  fn matches_component(
    &self,
    dv: &mut Self::DocValues<'_>,
    query_relation: QueryRelation,
    component: &QueryComponent2D<Self::Geometry>,
  ) -> Result<bool> {
    let r = dv.base_mut().relate(component)?;
    if r != Relation::CellOutsideQuery {
      if query_relation == QueryRelation::Within {
        return Ok(r == Relation::CellInsideQuery);
      }
      return Ok(true);
    }
    Ok(false)
  }
}

pub struct ShapeDocValuesWeight<Q: SpatialQueryBase>(pub(super) SpatialWeight<Q>);

impl<Q, IRC> SegmentCacheable<IRC> for ShapeDocValuesWeight<Q>
where
  Q: BaseShapeDocValuesQuery,
  IRC: IndexReaderContext + 'static,
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    <SpatialWeight<Q> as SegmentCacheable<IRC>>::is_cacheable(&self.0, ctx)
  }
}

impl<Q, IRC, SIM> Weight<IRC, SIM> for ShapeDocValuesWeight<Q>
where
  SIM: Similarity,
  Q: BaseShapeDocValuesQuery + 'static,
  for<'a> QueryRef<'a>: From<&'a Q>,
  IRC: IndexReaderContext + 'static,
{
  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let scorer = self.scorer(context, searcher)?;
    self.0.base.explain_with(scorer, doc, || {
      QueryRef::from(&self.0.parent_query).to_string("")
    })
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.0.parent_query).into()
  }

  type ScorerSupplier =
    ShapeDocValuesScorerSupplier<<IRCLeafReader<IRC> as LeafReader>::BinaryDocValues, Q>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    BaseShapeDocValuesQuery::get_scorer_supplier(
      &self.0.parent_query,
      context.reader(),
      self.0.score_mode,
      self.0.base.score(),
    )
  }
}

pub struct ShapeDocValuesTwoPhaseIterator<S, Q> {
  values: S,
  query: Q,
}

impl<S, Q> ApproximationDISI for ShapeDocValuesTwoPhaseIterator<S, Q>
where
  S: BinaryDocValues,
{
  fn approx_doc_id(&self) -> i32 {
    self.values.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.values.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.values.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.values.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.values.cost()
  }
}

impl<S, Q> ApproximationBitSetAccess for ShapeDocValuesTwoPhaseIterator<S, Q>
where
  S: BinaryDocValues,
{
  fn approx_is_bit_iter(&self) -> bool {
    self.values.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.values.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.values.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.values.bit_set_length()
  }
}

impl<S: BinaryDocValues, Q: BaseShapeDocValuesQuery> TwoPhaseIterator
  for ShapeDocValuesTwoPhaseIterator<S, Q>
{
  fn matches(&mut self) -> Result<bool> {
    let binary_value = self.values.binary_value()?;
    let mut dv = self
      .query
      .get_shape_doc_values(binary_value.as_bytes_ref())?;
    self.query.r#match(&mut dv)
  }

  fn match_cost(&self) -> f32 {
    self.query.match_cost()
  }
}

pub struct ShapeDocValuesScorerSupplier<S, Q> {
  iterator: Option<ShapeDocValuesTwoPhaseIterator<S, Q>>,
  boost: f32,
  score_mode: ScoreMode,
}

impl<IRC, S, Q, SIM> ScorerSupplier<IRC, SIM> for ShapeDocValuesScorerSupplier<S, Q>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  S: BinaryDocValues + 'static,
  Q: BaseShapeDocValuesQuery + 'static,
{
  type Scorer = ConstantScoreTwoPhaseScorer<ShapeDocValuesTwoPhaseIterator<S, Q>>;
  type BulkScorer = DefaultBulkScorer<Self::Scorer>;

  fn get(
    &mut self,
    _lead_cost: i64,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let iterator = self
      .iterator
      .take()
      .ok_or_else(|| LuceneError::illegal_state("scorer already obtained"))?;
    Ok(ConstantScoreScorer::from_tpi(
      self.boost,
      self.score_mode,
      iterator,
    ))
  }

  fn bulk_scorer(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::BulkScorer>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(Some(self.default_bulk_scorer(context, searcher)?))
  }

  fn cost(
    &mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(i64::from(context.reader().max_doc()?))
  }
}
