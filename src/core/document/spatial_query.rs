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
use crate::core::document::shape_field::QueryRelation;
use crate::core::geo::component2d::{WithinRelation, point_in_triangle};
use crate::core::geo::geo_encoding_utils::{MAX_LON_ENCODED, MIN_LON_ENCODED};
use crate::core::geo::geo_utils::GeoUtils;
use crate::core::geo::geometry::Geometry;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::point_values::{IntersectVisitor, PointValues, Relation};
use crate::core::search::constant_score_scorer::ConstantScoreDisiScorer;
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::doc_id_set_iterator::{
  AllDISI, DocIdSetIterator, DocIdSetIteratorEnum2, EmptyDISI,
};
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{QueryRef, QueryWeightSs};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::Weight;
use crate::core::util::HasIdentity;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::bits::Bits;
use crate::core::util::doc_id_set_builder::DocIdSetBuilder;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Base query data for spatial geometries.
///
/// Common immutable state and scorer/visitor machinery live here, while concrete shape queries
/// provide their own [`SpatialVisitor`] implementation.
#[derive(Clone)]
pub struct SpatialQuery<G, C> {
  /// field name
  pub(crate) field: String,
  /// query relation
  pub(crate) query_relation: QueryRelation,
  pub(crate) geometries: Arc<[G]>,
  pub(crate) sub: C,
  id: Identity,
}

impl<G, C> SpatialQuery<G, C> {
  pub(crate) fn from_geometries<FName, I, F>(
    field: FName,
    query_relation: QueryRelation,
    geometries: I,
    create_component2d: F,
  ) -> Result<Self>
  where
    FName: Into<String>,
    I: IntoIterator<Item = G>,
    F: FnOnce(&[G]) -> Result<C>,
  {
    let field = field.into();
    let geometries: Arc<[G]> = geometries.into_iter().collect();
    let sub = create_component2d(&geometries)?;
    Ok(Self {
      field,
      query_relation,
      geometries,
      sub,
      id: Identity::new(),
    })
  }
}

pub trait SpatialQueryBase: Sized {
  const QUERY_NAME: &'static str;
  type SpatialVisitor: SpatialVisitor;
  fn get_spatial_visitor(&self) -> Result<Self::SpatialVisitor>;

  // Overrides run after the shared fields, corresponding to super.equalsTo and super.hashCode.
  fn equals_to<G: Geometry>(
    _query: &SpatialQuery<G, Self>,
    _other: &SpatialQuery<G, Self>,
  ) -> bool {
    true
  }

  fn hash_code<G: Geometry, H: Hasher>(_query: &SpatialQuery<G, Self>, _state: &mut H) {}
}

/// Visitor used for walking the BKD tree.
pub trait SpatialVisitor {
  /// relates a range of points (internal node) to the query
  fn relate(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation>;

  /// intersects predicate. Called when constructing a scorer.
  fn intersects(&self, packed_value: &[u8]) -> Result<bool>;

  /// within predicate. Called when constructing a scorer.
  fn within(&self, packed_value: &[u8]) -> Result<bool>;

  /// Checks performed when the CONTAINS visitor is constructed, before visiting triangles.
  fn check_contains(&self) -> Result<()> {
    Ok(())
  }

  /// contains function. Called when constructing a scorer.
  fn contains(&self, packed_value: &[u8]) -> Result<WithinRelation>;

  fn contains_predicate(&self, packed_value: &[u8]) -> Result<bool> {
    self.check_contains()?;
    Ok(self.contains(packed_value)? == WithinRelation::Candidate)
  }

  fn get_inner_relation(
    &self,
    query_relation: QueryRelation,
    min_packed_value: &[u8],
    max_packed_value: &[u8],
  ) -> Result<Relation> {
    let relation = self.relate(min_packed_value, max_packed_value)?;
    if query_relation == QueryRelation::Disjoint {
      Ok(transpose_relation(relation))
    } else {
      Ok(relation)
    }
  }

  fn get_leaf_predicate(&self, query_relation: QueryRelation, packed_value: &[u8]) -> Result<bool> {
    match query_relation {
      QueryRelation::Intersects => self.intersects(packed_value),
      QueryRelation::Within => self.within(packed_value),
      QueryRelation::Disjoint => Ok(!self.intersects(packed_value)?),
      QueryRelation::Contains => self.contains_predicate(packed_value),
    }
  }
}
impl<T> SpatialVisitor for &T
where
  T: SpatialVisitor,
{
  fn relate(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    (*self).relate(min_packed_value, max_packed_value)
  }

  fn intersects(&self, packed_value: &[u8]) -> Result<bool> {
    (*self).intersects(packed_value)
  }

  fn within(&self, packed_value: &[u8]) -> Result<bool> {
    (*self).within(packed_value)
  }

  fn check_contains(&self) -> Result<()> {
    (*self).check_contains()
  }

  fn contains(&self, packed_value: &[u8]) -> Result<WithinRelation> {
    (*self).contains(packed_value)
  }

  fn contains_predicate(&self, packed_value: &[u8]) -> Result<bool> {
    (*self).contains_predicate(packed_value)
  }

  fn get_inner_relation(
    &self,
    query_relation: QueryRelation,
    min_packed_value: &[u8],
    max_packed_value: &[u8],
  ) -> Result<Relation> {
    (*self).get_inner_relation(query_relation, min_packed_value, max_packed_value)
  }

  fn get_leaf_predicate(&self, query_relation: QueryRelation, packed_value: &[u8]) -> Result<bool> {
    (*self).get_leaf_predicate(query_relation, packed_value)
  }
}
impl<T> SpatialVisitor for Arc<T>
where
  T: SpatialVisitor,
{
  fn relate(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    (**self).relate(min_packed_value, max_packed_value)
  }

  fn intersects(&self, packed_value: &[u8]) -> Result<bool> {
    (**self).intersects(packed_value)
  }

  fn within(&self, packed_value: &[u8]) -> Result<bool> {
    (**self).within(packed_value)
  }

  fn check_contains(&self) -> Result<()> {
    (**self).check_contains()
  }

  fn contains(&self, packed_value: &[u8]) -> Result<WithinRelation> {
    (**self).contains(packed_value)
  }

  fn contains_predicate(&self, packed_value: &[u8]) -> Result<bool> {
    (**self).contains_predicate(packed_value)
  }

  fn get_inner_relation(
    &self,
    query_relation: QueryRelation,
    min_packed_value: &[u8],
    max_packed_value: &[u8],
  ) -> Result<Relation> {
    (**self).get_inner_relation(query_relation, min_packed_value, max_packed_value)
  }

  fn get_leaf_predicate(&self, query_relation: QueryRelation, packed_value: &[u8]) -> Result<bool> {
    (**self).get_leaf_predicate(query_relation, packed_value)
  }
}

impl<G, C> SpatialQuery<G, C> {
  pub(crate) fn visit<QV>(&self, visitor: &mut QV, query: QueryRef<'_>) -> Result<()>
  where
    QV: QueryVisitor,
  {
    if visitor.accept_field(&self.field) {
      visitor.visit_leaf(query)?;
    }
    Ok(())
  }

  fn query_is_cacheable<R: LeafReader>(&self, _ctx: &LeafReaderContext<R>) -> Result<bool> {
    Ok(true)
  }
}

impl<G, C> SpatialQuery<G, C>
where
  C: SpatialQueryBase + 'static,
  for<'a> QueryRef<'a>: From<&'a SpatialQuery<G, C>>,
  G: Geometry + 'static,
{
  fn get_scorer_supplier<R, SS>(
    &self,
    reader: &R,
    spatial_visitor: &Arc<C::SpatialVisitor>,
    score_mode: ScoreMode,
    score: f32,
  ) -> Result<Option<SS>>
  where
    R: LeafReader,
    SS: From<ScorerSupplierImpl>
      + From<Box<RelationScorerSupplier<R::PointValues, Arc<C::SpatialVisitor>>>>,
  {
    let field = self.field.as_str();
    let values = match reader.get_point_values(field)? {
      Some(values) => values,
      // No docs in this segment had any points fields.
      None => return Ok(None),
    };
    let field_infos = reader.get_field_infos()?;
    if field_infos.field_info_by_name(field)?.is_none() {
      // No docs in this segment indexed this field at all.
      return Ok(None);
    }
    let query_relation = self.get_query_relation();
    let min_packed_value = values
      .get_min_packed_value()?
      .ok_or_else(|| LuceneError::illegal_state("min_packed_value is None"))?;
    let max_packed_value = values
      .get_max_packed_value()?
      .ok_or_else(|| LuceneError::illegal_state("max_packed_value is None"))?;
    let rel = spatial_visitor.get_inner_relation(
      query_relation,
      min_packed_value.as_ref(),
      max_packed_value.as_ref(),
    )?;
    if rel == Relation::CellOutsideQuery
      || (rel == Relation::CellInsideQuery && query_relation == QueryRelation::Contains)
    {
      // No documents match the query.
      return Ok(None);
    }
    let doc_count = values.get_doc_count()?;
    let max_doc = reader.max_doc()?;
    if doc_count == max_doc && rel == Relation::CellInsideQuery {
      // All documents match the query.
      Ok(Some(
        ScorerSupplierImpl::new(score, score_mode, max_doc).into(),
      ))
    } else {
      if query_relation != QueryRelation::Intersects
        && query_relation != QueryRelation::Contains
        && values.get_doc_count()? as usize != values.size()?
        && !has_any_hits(spatial_visitor, query_relation, &values)?
      {
        // First we check if we have any hits so we are fast in the adversarial case where
        // the shape does not match any documents and we are in the dense case
        return Ok(None);
      }

      // Walk the tree to get matching documents.
      Ok(Some(
        Box::new(RelationScorerSupplier::new(
          values,
          spatial_visitor.clone(),
          query_relation,
          field.to_string(),
          score,
          score_mode,
          max_doc,
        ))
        .into(),
      ))
    }
  }

  pub(crate) fn inner_create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<SpatialWeight<G, C>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    Self: Sized,
    C: Send + Sync,
    G: Send + Sync,
    C::SpatialVisitor: Send + Sync,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let spatial_visitor = self.sub.get_spatial_visitor()?;
    let spatial_weight = SpatialWeight::new(self, spatial_visitor, boost, *score_mode);
    Ok(spatial_weight)
  }
}

impl<G, C> Debug for SpatialQuery<G, C> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl<G, C> HasIdentity for SpatialQuery<G, C> {
  fn identity(&self) -> &Identity {
    &self.id
  }
}
impl<G, C> SpatialQuery<G, C> {
  /// returns the field name
  pub fn get_field(&self) -> &str {
    &self.field
  }

  /// returns the query relation
  pub fn get_query_relation(&self) -> QueryRelation {
    self.query_relation
  }
}

impl<G, C> Hash for SpatialQuery<G, C>
where
  G: Geometry,
  C: SpatialQueryBase,
{
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field.hash(state);
    self.query_relation.hash(state);
    self.geometries.hash(state);
    C::hash_code(self, state);
  }
}

impl<G, C> PartialEq for SpatialQuery<G, C>
where
  G: Geometry,
  C: SpatialQueryBase,
{
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field
      && self.query_relation == other.query_relation
      && self.geometries == other.geometries
      && C::equals_to(self, other)
  }
}

impl<G, C> Eq for SpatialQuery<G, C>
where
  G: Geometry,
  C: SpatialQueryBase,
{
}
pub struct SpatialWeight<G, C>
where
  C: SpatialQueryBase,
  G: Geometry,
{
  parent_query: SpatialQuery<G, C>,
  base: ConstantScoreWeight,
  spatial_visitor: Arc<C::SpatialVisitor>,
  score_mode: ScoreMode,
}
impl<G, C> SpatialWeight<G, C>
where
  C: SpatialQueryBase,
  G: Geometry,
{
  pub fn new(
    query: SpatialQuery<G, C>,
    spatial_visitor: C::SpatialVisitor,
    boost: f32,
    score_mode: ScoreMode,
  ) -> Self {
    let parent_query = query;
    let base = ConstantScoreWeight::new(boost);
    Self {
      parent_query,
      base,
      spatial_visitor: Arc::new(spatial_visitor),
      score_mode,
    }
  }
}

impl<G, C, IRC> SegmentCacheable<IRC> for SpatialWeight<G, C>
where
  C: SpatialQueryBase,
  G: Geometry,
  IRC: IndexReaderContext + 'static,
{
  fn is_cacheable(&self, ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    self.parent_query.query_is_cacheable(ctx)
  }
}

impl<G, C, IRC, SIM> Weight<IRC, SIM> for SpatialWeight<G, C>
where
  SIM: Similarity,
  C: SpatialQueryBase + 'static,
  for<'a> QueryRef<'a>: From<&'a SpatialQuery<G, C>>,
  G: Geometry + 'static,
  IRC: IndexReaderContext + 'static,
  QueryWeightSs<IRC, SIM>: From<
    Box<
      RelationScorerSupplier<
        <IRCLeafReader<IRC> as LeafReader>::PointValues,
        Arc<C::SpatialVisitor>,
      >,
    >,
  >,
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
    self.base.explain(
      scorer,
      doc,
      QueryRef::from(&self.parent_query).to_string("")?,
    )
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.parent_query).into()
  }

  type ScorerSupplier = QueryWeightSs<IRC, SIM>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let reader = context.reader();
    self.parent_query.get_scorer_supplier(
      reader,
      &self.spatial_visitor,
      self.score_mode,
      self.base.score(),
    )
  }
}

impl<G, C> SpatialQuery<G, C> {
  pub fn transpose_relation(r: Relation) -> Relation {
    transpose_relation(r)
  }
}

pub fn transpose_relation(r: Relation) -> Relation {
  match r {
    Relation::CellInsideQuery => Relation::CellOutsideQuery,
    Relation::CellOutsideQuery => Relation::CellInsideQuery,
    Relation::CellCrossesQuery => Relation::CellCrossesQuery,
  }
}

/// Utility struct implementing constant-score logic for INTERSECT, WITHIN, DISJOINT,
/// and CONTAINS.
pub struct RelationScorerSupplier<PV, V> {
  values: PV,
  spatial_visitor: V,
  query_relation: QueryRelation,
  field: String,
  score: f32,
  score_mode: ScoreMode,
  max_doc: i32,
  cost: i64,
}

type SpatialScorer = crate::core::search::scorer::ScorerEnum3<
  ConstantScoreDisiScorer<BitSetIterator<FixedBitSet>>,
  ConstantScoreDisiScorer<DocIdSetIteratorEnum2<EmptyDISI, BitSetIterator<FixedBitSet>>>,
  ConstantScoreDisiScorer<crate::core::util::doc_id_set_builder::OwnedDocIdSetBuilderIterator>,
>;
impl<PV, V> RelationScorerSupplier<PV, V> {
  #[allow(clippy::too_many_arguments)]
  pub fn new<FName>(
    values: PV,
    spatial_visitor: V,
    query_relation: QueryRelation,
    field: FName,
    score: f32,
    score_mode: ScoreMode,
    max_doc: i32,
  ) -> Self
  where
    FName: Into<String>,
  {
    let field = field.into();
    Self {
      values,
      spatial_visitor,
      query_relation,
      field,
      score,
      score_mode,
      max_doc,
      cost: -1,
    }
  }
}

impl<PV, V> RelationScorerSupplier<PV, V>
where
  PV: PointValues,
  V: SpatialVisitor,
{
  fn get_scorer(&mut self) -> Result<SpatialScorer> {
    match self.query_relation {
      QueryRelation::Intersects => self.get_sparse_scorer(),
      QueryRelation::Contains => self.get_contains_dense_scorer(),
      QueryRelation::Within | QueryRelation::Disjoint => {
        if self.values.get_doc_count()? as usize == self.values.size()? {
          self.get_sparse_scorer()
        } else {
          self.get_dense_scorer()
        }
      },
    }
  }

  fn get_sparse_scorer(&mut self) -> Result<SpatialScorer> {
    let max_doc = self.max_doc as usize;
    if self.query_relation == QueryRelation::Disjoint
      && self.values.get_doc_count()? == self.max_doc
      && self.values.get_doc_count()? as usize == self.values.size()?
      && self.cost_value()? > self.max_doc as i64 / 2
    {
      // If all docs have exactly one value and the cost is greater
      // than half the leaf size then maybe we can make things faster
      // by computing the set of documents that do NOT match the query
      let mut result = FixedBitSet::new(max_doc);
      result.set_with_range(0, max_doc);
      let cost = {
        let mut visitor = get_inverse_dense_visitor(
          &self.spatial_visitor,
          self.query_relation,
          &mut result,
          self.max_doc as i64,
        );
        self.values.intersect(&mut visitor)?;
        visitor.cost
      };
      let iterator = BitSetIterator::new(result, cost)?;
      Ok(SpatialScorer::A(ConstantScoreScorer::from_disi(
        self.score,
        self.score_mode,
        iterator,
      )))
    } else if (self.values.get_doc_count()? as usize) < (self.values.size()? >> 2) {
      let mut result = FixedBitSet::new(max_doc);
      let cost = {
        let mut visitor =
          get_intersects_dense_visitor(&self.spatial_visitor, self.query_relation, &mut result, 0);
        self.values.intersect(&mut visitor)?;
        visitor.cost
      };
      debug_assert!(cost > 0 || result.cardinality() == 0);
      let iterator = if cost == 0 {
        DocIdSetIteratorEnum2::A(EmptyDISI::new())
      } else {
        DocIdSetIteratorEnum2::B(BitSetIterator::new(result, cost)?)
      };
      Ok(SpatialScorer::B(ConstantScoreScorer::from_disi(
        self.score,
        self.score_mode,
        iterator,
      )))
    } else {
      let mut doc_id_set_builder =
        DocIdSetBuilder::from_point_values(self.max_doc, &self.values, &self.field)?;
      self.values.intersect(&mut get_sparse_visitor(
        &self.spatial_visitor,
        self.query_relation,
        &mut doc_id_set_builder,
      ))?;
      let iterator = doc_id_set_builder.build_iterator()?;
      Ok(SpatialScorer::C(ConstantScoreScorer::from_disi(
        self.score,
        self.score_mode,
        iterator,
      )))
    }
  }

  fn get_dense_scorer(&mut self) -> Result<SpatialScorer> {
    let max_doc = self.max_doc as usize;
    let mut result = FixedBitSet::new(max_doc);
    let cost;
    if self.values.get_doc_count()? == self.max_doc {
      // In this case we can spare one visit to the tree, all documents
      // are potential matches
      result.set_with_range(0, max_doc);
      cost = {
        let mut visitor = get_inverse_dense_visitor(
          &self.spatial_visitor,
          self.query_relation,
          &mut result,
          self.values.size()? as i64,
        );
        // Remove false positives
        self.values.intersect(&mut visitor)?;
        visitor.cost
      };
    } else {
      let mut excluded = FixedBitSet::new(max_doc);
      cost = {
        let mut visitor = get_dense_visitor(
          &self.spatial_visitor,
          self.query_relation,
          &mut result,
          &mut excluded,
        );
        self.values.intersect(&mut visitor)?;
        visitor.cost
      };
      result.and_not_fixed_bit_set(&excluded);
      let mut visitor =
        get_shallow_inverse_dense_visitor(&self.spatial_visitor, self.query_relation, &mut result);
      // Remove false positives, we only care about the inner nodes as intersecting
      // leaf nodes have been already taken into account. Unfortunately this
      // process still reads the leaf nodes.
      self.values.intersect(&mut visitor)?;
    }
    debug_assert!(cost > 0 || result.cardinality() == 0);
    let iterator = if cost == 0 {
      DocIdSetIteratorEnum2::A(EmptyDISI::new())
    } else {
      DocIdSetIteratorEnum2::B(BitSetIterator::new(result, cost)?)
    };
    Ok(SpatialScorer::B(ConstantScoreScorer::from_disi(
      self.score,
      self.score_mode,
      iterator,
    )))
  }

  fn get_contains_dense_scorer(&mut self) -> Result<SpatialScorer> {
    let max_doc = self.max_doc as usize;
    let mut result = FixedBitSet::new(max_doc);
    let mut excluded = FixedBitSet::new(max_doc);
    let cost = {
      let mut visitor = get_contains_dense_visitor(
        &self.spatial_visitor,
        self.query_relation,
        &mut result,
        &mut excluded,
      )?;
      self.values.intersect(&mut visitor)?;
      visitor.cost
    };
    result.and_not_fixed_bit_set(&excluded);
    debug_assert!(cost > 0 || result.cardinality() == 0);
    let iterator = if cost == 0 {
      DocIdSetIteratorEnum2::A(EmptyDISI::new())
    } else {
      DocIdSetIteratorEnum2::B(BitSetIterator::new(result, cost)?)
    };
    Ok(SpatialScorer::B(ConstantScoreScorer::from_disi(
      self.score,
      self.score_mode,
      iterator,
    )))
  }

  fn cost_value(&mut self) -> Result<i64> {
    if self.cost == -1 {
      self.cost = self.values.estimate_doc_count(&get_estimate_visitor(
        &self.spatial_visitor,
        self.query_relation,
      ))?;
      debug_assert!(self.cost >= 0);
    }
    Ok(self.cost)
  }
}

impl<IRC, PV, V, SIM> ScorerSupplier<IRC, SIM> for RelationScorerSupplier<PV, V>
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
  PV: PointValues,
  V: SpatialVisitor,
{
  type Scorer = SpatialScorer;
  type BulkScorer = crate::core::search::weight::DefaultBulkScorer<Self::Scorer>;

  fn get(
    &mut self,
    _lead_cost: i64,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.get_scorer()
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
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.cost_value()
  }
}
pub struct ScorerSupplierImpl {
  score: f32,
  score_mode: ScoreMode,
  max_doc: i32,
}
impl ScorerSupplierImpl {
  pub fn new(score: f32, score_mode: ScoreMode, max_doc: i32) -> Self {
    Self {
      score,
      score_mode,
      max_doc,
    }
  }
}
impl<IRC, SIM> ScorerSupplier<IRC, SIM> for ScorerSupplierImpl
where
  SIM: Similarity,
  IRC: IndexReaderContext + 'static,
{
  type Scorer = ConstantScoreDisiScorer<AllDISI>;
  type BulkScorer = crate::core::search::weight::DefaultBulkScorer<Self::Scorer>;

  fn get(
    &mut self,
    _lead_cost: i64,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Scorer>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(ConstantScoreScorer::from_disi(
      self.score,
      self.score_mode,
      AllDISI::new(self.max_doc),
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
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<i64>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(self.max_doc as i64)
  }
}
/// create a visitor for calculating point count estimates for the provided relation
fn get_estimate_visitor<V>(
  spatial_visitor: V,
  query_relation: QueryRelation,
) -> EstimateVisitor<impl SpatialVisitor>
where
  V: SpatialVisitor,
{
  EstimateVisitor::new(spatial_visitor, query_relation)
}
struct EstimateVisitor<V> {
  spatial_visitor: V,
  query_relation: QueryRelation,
}

impl<V> EstimateVisitor<V> {
  fn new(spatial_visitor: V, query_relation: QueryRelation) -> Self {
    Self {
      spatial_visitor,
      query_relation,
    }
  }
}

impl<V> IntersectVisitor for EstimateVisitor<V>
where
  V: SpatialVisitor,
{
  fn visit(&mut self, _doc_id: i32) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn visit_with_packed_value(&mut self, _doc_id: i32, _packed_value: &[u8]) -> Result<()> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    self
      .spatial_visitor
      .get_inner_relation(self.query_relation, min_packed_value, max_packed_value)
  }
}
/// create a visitor that adds documents that match the query using a sparse bitset.
/// (Used by INTERSECT when the number of docs <= 4 * number of points )
fn get_sparse_visitor<V>(
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &mut DocIdSetBuilder,
) -> SparseVisitor<'_, impl SpatialVisitor>
where
  V: SpatialVisitor,
{
  SparseVisitor::new(spatial_visitor, query_relation, result)
}
struct SparseVisitor<'a, V> {
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &'a mut DocIdSetBuilder,
}

impl<'a, V> SparseVisitor<'a, V> {
  fn new(
    spatial_visitor: V,
    query_relation: QueryRelation,
    result: &'a mut DocIdSetBuilder,
  ) -> Self {
    Self {
      spatial_visitor,
      query_relation,
      result,
    }
  }
}

impl<V> IntersectVisitor for SparseVisitor<'_, V>
where
  V: SpatialVisitor,
{
  fn grow(&mut self, count: usize) -> Result<()> {
    self.result.grow(count)?;
    Ok(())
  }

  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.result.add_doc(doc_id)?;
    Ok(())
  }

  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    self.result.add_disi(iterator)
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    if self
      .spatial_visitor
      .get_leaf_predicate(self.query_relation, packed_value)?
    {
      self.visit(doc_id)?;
    }
    Ok(())
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    if self
      .spatial_visitor
      .get_leaf_predicate(self.query_relation, packed_value)?
    {
      self.result.add_disi(iterator)?;
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    self
      .spatial_visitor
      .get_inner_relation(self.query_relation, min_packed_value, max_packed_value)
  }
}
/// Scorer used for INTERSECTS when the number of points > 4 * number of docs
fn get_intersects_dense_visitor<V>(
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &mut FixedBitSet,
  cost: i64,
) -> IntersectsDenseVisitor<'_, V> {
  IntersectsDenseVisitor::new(spatial_visitor, query_relation, result, cost)
}
struct IntersectsDenseVisitor<'a, V> {
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &'a mut FixedBitSet,
  cost: i64,
}

impl<'a, V> IntersectsDenseVisitor<'a, V> {
  fn new(
    spatial_visitor: V,
    query_relation: QueryRelation,
    result: &'a mut FixedBitSet,
    cost: i64,
  ) -> Self {
    Self {
      spatial_visitor,
      query_relation,
      result,
      cost,
    }
  }
}

impl<V> IntersectVisitor for IntersectsDenseVisitor<'_, V>
where
  V: SpatialVisitor,
{
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.result.set(doc_id as usize)?;
    self.cost += 1;
    Ok(())
  }

  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    BitSet::or(self.result, iterator)?;
    self.cost += iterator.cost()?;
    Ok(())
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    if !self.result.get(doc_id as usize)?
      && self
        .spatial_visitor
        .get_leaf_predicate(self.query_relation, packed_value)?
    {
      self.visit(doc_id)?;
    }
    Ok(())
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    if self
      .spatial_visitor
      .get_leaf_predicate(self.query_relation, packed_value)?
    {
      self.visit_with_iterator(iterator)?;
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    self
      .spatial_visitor
      .get_inner_relation(self.query_relation, min_packed_value, max_packed_value)
  }
}
/// create a visitor that adds documents that match the query using a dense bitset; used with WITHIN & DISJOINT
fn get_dense_visitor<'a, V>(
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &'a mut FixedBitSet,
  excluded: &'a mut FixedBitSet,
) -> DenseVisitor<'a, V> {
  DenseVisitor::new(spatial_visitor, query_relation, result, excluded)
}
struct DenseVisitor<'a, V> {
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &'a mut FixedBitSet,
  excluded: &'a mut FixedBitSet,
  cost: i64,
}

impl<'a, V> DenseVisitor<'a, V> {
  fn new(
    spatial_visitor: V,
    query_relation: QueryRelation,
    result: &'a mut FixedBitSet,
    excluded: &'a mut FixedBitSet,
  ) -> Self {
    Self {
      spatial_visitor,
      query_relation,
      result,
      excluded,
      cost: 0,
    }
  }
}

impl<V> IntersectVisitor for DenseVisitor<'_, V>
where
  V: SpatialVisitor,
{
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.result.set(doc_id as usize)?;
    self.cost += 1;
    Ok(())
  }

  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    BitSet::or(self.result, iterator)?;
    self.cost += iterator.cost()?;
    Ok(())
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    let doc_index = doc_id as usize;
    if !self.excluded.get(doc_index)? {
      if self
        .spatial_visitor
        .get_leaf_predicate(self.query_relation, packed_value)?
      {
        self.visit(doc_id)?;
      } else {
        self.excluded.set(doc_index)?;
      }
    }
    Ok(())
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    if self
      .spatial_visitor
      .get_leaf_predicate(self.query_relation, packed_value)?
    {
      self.visit_with_iterator(iterator)?;
    } else {
      BitSet::or(self.excluded, iterator)?;
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    self
      .spatial_visitor
      .get_inner_relation(self.query_relation, min_packed_value, max_packed_value)
  }
}
/// create a visitor that adds documents that match the query using a dense bitset; used with CONTAINS
fn get_contains_dense_visitor<'a, V: SpatialVisitor>(
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &'a mut FixedBitSet,
  excluded: &'a mut FixedBitSet,
) -> Result<ContainsDenseVisitor<'a, V>> {
  spatial_visitor.check_contains()?;
  Ok(ContainsDenseVisitor::new(
    spatial_visitor,
    query_relation,
    result,
    excluded,
  ))
}
struct ContainsDenseVisitor<'a, V> {
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &'a mut FixedBitSet,
  excluded: &'a mut FixedBitSet,
  cost: i64,
}

impl<'a, V> ContainsDenseVisitor<'a, V> {
  fn new(
    spatial_visitor: V,
    query_relation: QueryRelation,
    result: &'a mut FixedBitSet,
    excluded: &'a mut FixedBitSet,
  ) -> Self {
    Self {
      spatial_visitor,
      query_relation,
      result,
      excluded,
      cost: 0,
    }
  }
}

impl<V> IntersectVisitor for ContainsDenseVisitor<'_, V>
where
  V: SpatialVisitor,
{
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.excluded.set(doc_id as usize)?;
    Ok(())
  }

  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    BitSet::or(self.excluded, iterator)
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    let doc_index = doc_id as usize;
    if !self.excluded.get(doc_index)? {
      match self.spatial_visitor.contains(packed_value)? {
        WithinRelation::Candidate => {
          self.cost += 1;
          self.result.set(doc_index)?;
        },
        WithinRelation::NotWithin => self.excluded.set(doc_index)?,
        WithinRelation::Disjoint => {},
      }
    }
    Ok(())
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    let within = self.spatial_visitor.contains(packed_value)?;
    loop {
      let doc_id = iterator.next_doc()?;
      if doc_id == NO_MORE_DOCS {
        break;
      }
      match within {
        WithinRelation::Candidate => {
          self.cost += 1;
          self.result.set(doc_id as usize)?;
        },
        WithinRelation::NotWithin => self.excluded.set(doc_id as usize)?,
        WithinRelation::Disjoint => {},
      }
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    self
      .spatial_visitor
      .get_inner_relation(self.query_relation, min_packed_value, max_packed_value)
  }
}
/// create a visitor that clears documents that do not match the polygon query using a dense bitset; used with WITHIN & DISJOINT
fn get_inverse_dense_visitor<V>(
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &mut FixedBitSet,
  cost: i64,
) -> InverseDenseVisitor<'_, V> {
  InverseDenseVisitor::new(spatial_visitor, query_relation, result, cost)
}
struct InverseDenseVisitor<'a, V> {
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &'a mut FixedBitSet,
  cost: i64,
}

impl<'a, V> InverseDenseVisitor<'a, V> {
  fn new(
    spatial_visitor: V,
    query_relation: QueryRelation,
    result: &'a mut FixedBitSet,
    cost: i64,
  ) -> Self {
    Self {
      spatial_visitor,
      query_relation,
      result,
      cost,
    }
  }
}

impl<V> IntersectVisitor for InverseDenseVisitor<'_, V>
where
  V: SpatialVisitor,
{
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.result.clear_with_index(doc_id as usize)?;
    self.cost -= 1;
    Ok(())
  }

  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    self.result.and_not_iter(iterator)?;
    self.cost = (self.cost - iterator.cost()?).max(0);
    Ok(())
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    if self.result.get(doc_id as usize)?
      && !self
        .spatial_visitor
        .get_leaf_predicate(self.query_relation, packed_value)?
    {
      self.visit(doc_id)?;
    }
    Ok(())
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    if !self
      .spatial_visitor
      .get_leaf_predicate(self.query_relation, packed_value)?
    {
      self.visit_with_iterator(iterator)?;
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    Ok(transpose_relation(
      self.spatial_visitor.get_inner_relation(
        self.query_relation,
        min_packed_value,
        max_packed_value,
      )?,
    ))
  }
}
/// Create a visitor that clears documents that do not match the polygon query using a dense bitset; used with WITHIN & DISJOINT.
/// This visitor only takes into account inner nodes
fn get_shallow_inverse_dense_visitor<V>(
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &mut FixedBitSet,
) -> ShallowInverseDenseVisitor<'_, V> {
  ShallowInverseDenseVisitor::new(spatial_visitor, query_relation, result)
}
struct ShallowInverseDenseVisitor<'a, V> {
  spatial_visitor: V,
  query_relation: QueryRelation,
  result: &'a mut FixedBitSet,
}

impl<'a, V> ShallowInverseDenseVisitor<'a, V> {
  fn new(spatial_visitor: V, query_relation: QueryRelation, result: &'a mut FixedBitSet) -> Self {
    Self {
      spatial_visitor,
      query_relation,
      result,
    }
  }
}

impl<V> IntersectVisitor for ShallowInverseDenseVisitor<'_, V>
where
  V: SpatialVisitor,
{
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    self.result.clear_with_index(doc_id as usize)?;
    Ok(())
  }

  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    self.result.and_not_iter(iterator)
  }

  fn visit_with_packed_value(&mut self, _doc_id: i32, _packed_value: &[u8]) -> Result<()> {
    Ok(())
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    _iterator: &mut I,
    _packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    Ok(transpose_relation(
      self.spatial_visitor.get_inner_relation(
        self.query_relation,
        min_packed_value,
        max_packed_value,
      )?,
    ))
  }
}

struct HasAnyHitsVisitor<V> {
  spatial_visitor: V,
  query_relation: QueryRelation,
}

impl<V> HasAnyHitsVisitor<V> {
  fn new(spatial_visitor: V, query_relation: QueryRelation) -> Self {
    Self {
      spatial_visitor,
      query_relation,
    }
  }
}

impl<V> IntersectVisitor for HasAnyHitsVisitor<V>
where
  V: SpatialVisitor,
{
  fn visit(&mut self, _doc_id: i32) -> Result<()> {
    Err(LuceneError::collection_terminated(""))
  }

  fn visit_with_packed_value(&mut self, _doc_id: i32, packed_value: &[u8]) -> Result<()> {
    if self
      .spatial_visitor
      .get_leaf_predicate(self.query_relation, packed_value)?
    {
      Err(LuceneError::collection_terminated(""))
    } else {
      Ok(())
    }
  }

  fn visit_iterator_with_packed_value<I>(
    &mut self,
    _iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    if self
      .spatial_visitor
      .get_leaf_predicate(self.query_relation, packed_value)?
    {
      Err(LuceneError::collection_terminated(""))
    } else {
      Ok(())
    }
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    let rel = self.spatial_visitor.get_inner_relation(
      self.query_relation,
      min_packed_value,
      max_packed_value,
    )?;
    if rel == Relation::CellInsideQuery {
      Err(LuceneError::collection_terminated(""))
    } else {
      Ok(rel)
    }
  }
}

fn has_any_hits<PV, V>(
  spatial_visitor: &V,
  query_relation: QueryRelation,
  values: &PV,
) -> Result<bool>
where
  PV: PointValues,
  V: SpatialVisitor,
{
  let mut visitor = HasAnyHitsVisitor::new(spatial_visitor, query_relation);
  match values.intersect(&mut visitor) {
    Err(error) if matches!(error.kind(), LuceneErrorKind::CollectionTerminated(_)) => Ok(true),
    Err(e) => Err(e),
    Ok(()) => Ok(false),
  }
}

/// Holds spatial logic for a bounding box that works in the encoded space.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EncodedRectangle {
  pub(crate) min_x: i32,
  pub(crate) max_x: i32,
  pub(crate) min_y: i32,
  pub(crate) max_y: i32,
  pub(crate) wraps_coordinate_system: bool,
}

#[allow(clippy::collapsible_else_if)]
impl EncodedRectangle {
  pub(crate) fn new(
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
    wraps_coordinate_system: bool,
  ) -> Self {
    Self {
      min_x,
      max_x,
      min_y,
      max_y,
      wraps_coordinate_system,
    }
  }

  pub(crate) fn wraps_coordinate_system(&self) -> bool {
    self.wraps_coordinate_system
  }

  /// Checks if the rectangle contains the provided point.
  pub(crate) fn contains(&self, x: i32, y: i32) -> bool {
    if y < self.min_y || y > self.max_y {
      return false;
    }
    if self.wraps_coordinate_system() {
      !(x > self.max_x && x < self.min_x)
    } else {
      !(x > self.max_x || x < self.min_x)
    }
  }

  /// Checks if the rectangle intersects the provided line.
  pub(crate) fn intersects_line(&self, a_x: i32, a_y: i32, b_x: i32, b_y: i32) -> bool {
    if self.contains(a_x, a_y) || self.contains(b_x, b_y) {
      return true;
    }
    // check bounding boxes are disjoint
    if a_y.max(b_y) < self.min_y || a_y.min(b_y) > self.max_y {
      return false;
    }
    if self.wraps_coordinate_system {
      // crosses dateline
      if a_x.min(b_x) > self.max_x && a_x.max(b_x) < self.min_x {
        return false;
      }
    } else {
      if a_x.min(b_x) > self.max_x || a_x.max(b_x) < self.min_x {
        return false;
      }
    }
    // expensive part
    self.edge_intersects_query(a_x, a_y, b_x, b_y)
  }

  /// Checks if the rectangle intersects the provided triangle.
  pub(crate) fn intersects_triangle(
    &self,
    a_x: i32,
    a_y: i32,
    b_x: i32,
    b_y: i32,
    c_x: i32,
    c_y: i32,
  ) -> bool {
    // query contains any triangle points
    if self.contains(a_x, a_y) || self.contains(b_x, b_y) || self.contains(c_x, c_y) {
      return true;
    }
    // check bounding box of triangle
    let t_min_y = a_y.min(b_y).min(c_y);
    let t_max_y = a_y.max(b_y).max(c_y);
    // check bounding boxes are disjoint
    if t_max_y < self.min_y || t_min_y > self.max_y {
      return false;
    }
    let t_min_x = a_x.min(b_x).min(c_x);
    let t_max_x = a_x.max(b_x).max(c_x);
    if self.wraps_coordinate_system {
      // wraps coordinate system
      if t_min_x > self.max_x && t_max_x < self.min_x {
        return false;
      }
    } else {
      if t_min_x > self.max_x || t_max_x < self.min_x {
        return false;
      }
    }
    // expensive part
    point_in_triangle(
      t_min_x as f64,
      t_max_x as f64,
      t_min_y as f64,
      t_max_y as f64,
      self.min_x as f64,
      self.min_y as f64,
      a_x as f64,
      a_y as f64,
      b_x as f64,
      b_y as f64,
      c_x as f64,
      c_y as f64,
    ) || self.edge_intersects_query(a_x, a_y, b_x, b_y)
      || self.edge_intersects_query(b_x, b_y, c_x, c_y)
      || self.edge_intersects_query(c_x, c_y, a_x, a_y)
  }

  #[allow(dead_code, clippy::collapsible_if)]
  pub(crate) fn intersects_rectangle(
    &self,
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
  ) -> bool {
    // simple Y check
    if self.min_y > max_y || self.max_y < min_y {
      return false;
    }

    if self.min_x <= max_x {
      // if the triangle's minX is less than the query maxX
      if self.wraps_coordinate_system || self.max_x >= min_x {
        // intersects if the query box is wrapping (western box) or
        // the triangle maxX is greater than the query minX
        return true;
      }
    }

    self.wraps_coordinate_system
  }

  #[allow(dead_code)]
  pub(crate) fn contains_rectangle(&self, min_x: i32, max_x: i32, min_y: i32, max_y: i32) -> bool {
    self.min_x <= min_x && self.max_x >= max_x && self.min_y <= min_y && self.max_y >= max_y
  }

  /// Checks if the rectangle contains the provided line.
  pub(crate) fn contains_line(&self, a_x: i32, a_y: i32, b_x: i32, b_y: i32) -> bool {
    if a_y < self.min_y || b_y < self.min_y || a_y > self.max_y || b_y > self.max_y {
      return false;
    }
    if self.wraps_coordinate_system {
      // wraps coordinate system
      (a_x >= self.min_x && b_x >= self.min_x) || (a_x <= self.max_x && b_x <= self.max_x)
    } else {
      a_x >= self.min_x && b_x >= self.min_x && a_x <= self.max_x && b_x <= self.max_x
    }
  }

  /// Checks if the rectangle contains the provided triangle.
  pub(crate) fn contains_triangle(
    &self,
    a_x: i32,
    a_y: i32,
    b_x: i32,
    b_y: i32,
    c_x: i32,
    c_y: i32,
  ) -> bool {
    if a_y < self.min_y
      || b_y < self.min_y
      || c_y < self.min_y
      || a_y > self.max_y
      || b_y > self.max_y
      || c_y > self.max_y
    {
      return false;
    }
    if self.wraps_coordinate_system {
      // wraps coordinate system
      (a_x >= self.min_x && b_x >= self.min_x && c_x >= self.min_x)
        || (a_x <= self.max_x && b_x <= self.max_x && c_x <= self.max_x)
    } else {
      a_x >= self.min_x
        && b_x >= self.min_x
        && c_x >= self.min_x
        && a_x <= self.max_x
        && b_x <= self.max_x
        && c_x <= self.max_x
    }
  }

  /// Returns the Within relation to the provided line.
  pub(crate) fn within_line(
    &self,
    a_x: i32,
    a_y: i32,
    ab: bool,
    b_x: i32,
    b_y: i32,
  ) -> WithinRelation {
    if self.contains(a_x, a_y) || self.contains(b_x, b_y) {
      return WithinRelation::NotWithin;
    }
    if ab
      && Self::edge_intersects_box(
        a_x, a_y, b_x, b_y, self.min_x, self.max_x, self.min_y, self.max_y,
      )
    {
      return WithinRelation::NotWithin;
    }
    WithinRelation::Disjoint
  }

  /// Returns the Within relation to the provided triangle.
  #[allow(clippy::too_many_arguments)]
  pub(crate) fn within_triangle(
    &self,
    a_x: i32,
    a_y: i32,
    ab: bool,
    b_x: i32,
    b_y: i32,
    bc: bool,
    c_x: i32,
    c_y: i32,
    ca: bool,
  ) -> WithinRelation {
    // Points belong to the shape so if points are inside the rectangle then it cannot be within.
    if self.contains(a_x, a_y) || self.contains(b_x, b_y) || self.contains(c_x, c_y) {
      return WithinRelation::NotWithin;
    }

    // Bounding boxes disjoint?
    let t_min_y = a_y.min(b_y).min(c_y);
    let t_max_y = a_y.max(b_y).max(c_y);
    // check bounding boxes are disjoint
    if t_max_y < self.min_y || t_min_y > self.max_y {
      return WithinRelation::Disjoint;
    }
    let t_min_x = a_x.min(b_x).min(c_x);
    let t_max_x = a_x.max(b_x).max(c_x);
    if self.wraps_coordinate_system {
      // wraps coordinate system
      if t_min_x > self.max_x && t_max_x < self.min_x {
        return WithinRelation::Disjoint;
      }
    } else {
      if t_min_x > self.max_x || t_max_x < self.min_x {
        return WithinRelation::Disjoint;
      }
    }
    // If any of the edges intersects an edge belonging to the shape then it cannot be within.
    let mut relation = WithinRelation::Disjoint;
    if Self::edge_intersects_box(
      a_x, a_y, b_x, b_y, self.min_x, self.max_x, self.min_y, self.max_y,
    ) {
      if ab {
        return WithinRelation::NotWithin;
      } else {
        relation = WithinRelation::Candidate;
      }
    }
    if Self::edge_intersects_box(
      b_x, b_y, c_x, c_y, self.min_x, self.max_x, self.min_y, self.max_y,
    ) {
      if bc {
        return WithinRelation::NotWithin;
      } else {
        relation = WithinRelation::Candidate;
      }
    }

    if Self::edge_intersects_box(
      c_x, c_y, a_x, a_y, self.min_x, self.max_x, self.min_y, self.max_y,
    ) {
      if ca {
        return WithinRelation::NotWithin;
      } else {
        relation = WithinRelation::Candidate;
      }
    }
    // Check if shape is within the triangle
    if relation == WithinRelation::Candidate
      || point_in_triangle(
        t_min_x as f64,
        t_max_x as f64,
        t_min_y as f64,
        t_max_y as f64,
        self.min_x as f64,
        self.min_y as f64,
        a_x as f64,
        a_y as f64,
        b_x as f64,
        b_y as f64,
        c_x as f64,
        c_y as f64,
      )
    {
      return WithinRelation::Candidate;
    }
    relation
  }

  /// Returns true if the edge defined by (aX, aY) and (bX, bY) intersects the query.
  fn edge_intersects_query(&self, a_x: i32, a_y: i32, b_x: i32, b_y: i32) -> bool {
    if self.wraps_coordinate_system {
      return Self::edge_intersects_box(
        a_x,
        a_y,
        b_x,
        b_y,
        *MIN_LON_ENCODED,
        self.max_x,
        self.min_y,
        self.max_y,
      ) || Self::edge_intersects_box(
        a_x,
        a_y,
        b_x,
        b_y,
        self.min_x,
        *MAX_LON_ENCODED,
        self.min_y,
        self.max_y,
      );
    }
    Self::edge_intersects_box(
      a_x, a_y, b_x, b_y, self.min_x, self.max_x, self.min_y, self.max_y,
    )
  }

  /// Returns true if the edge defined by (aX, aY) and (bX, bY) intersects the box.
  #[allow(clippy::too_many_arguments)]
  fn edge_intersects_box(
    a_x: i32,
    a_y: i32,
    b_x: i32,
    b_y: i32,
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
  ) -> bool {
    if a_x.max(b_x) < min_x || a_x.min(b_x) > max_x || a_y.min(b_y) > max_y || a_y.max(b_y) < min_y
    {
      return false;
    }
    let (a_x, a_y, b_x, b_y) = (a_x as f64, a_y as f64, b_x as f64, b_y as f64);
    let (min_x, max_x, min_y, max_y) = (min_x as f64, max_x as f64, min_y as f64, max_y as f64);
    // Check the top, right, bottom and left edges in order.
    GeoUtils::line_crosses_line_with_boundary(a_x, a_y, b_x, b_y, min_x, max_y, max_x, max_y)
      || GeoUtils::line_crosses_line_with_boundary(a_x, a_y, b_x, b_y, max_x, max_y, max_x, min_y)
      || GeoUtils::line_crosses_line_with_boundary(a_x, a_y, b_x, b_y, max_x, min_y, min_x, min_y)
      || GeoUtils::line_crosses_line_with_boundary(a_x, a_y, b_x, b_y, min_x, min_y, min_x, max_y)
  }
}

impl<G, C: SpatialQueryBase> SpatialQuery<G, C>
where
  G: Geometry,
{
  pub(crate) fn default_to_string(&self, field: &str) -> Result<String> {
    let mut sb = String::new();
    sb.push_str(C::QUERY_NAME);
    sb.push(':');
    if self.field != field {
      sb.push_str(" field=");
      sb.push_str(&self.field);
      sb.push(':');
    }
    sb.push('[');
    for geometry in self.geometries.iter() {
      sb.push_str(&geometry.to_string());
      sb.push(',');
    }
    sb.push(']');
    Ok(sb)
  }
}
