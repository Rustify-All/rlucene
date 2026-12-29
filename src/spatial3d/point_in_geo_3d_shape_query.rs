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
use super::geom::bounded::Bounded;
use super::geom::standard_objects::{GeoMembershipShapeEnum, with_geo_membership_shape};
use super::geom::xyz_bounds::XYZBounds;
use super::point_in_shape_intersect_visitor::PointInShapeIntersectVisitor;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::point_values::PointValues;
use crate::core::search::constant_score_scorer::{ConstantScoreDisiScorer, ConstantScoreScorer};
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{QueryBase, QueryRef};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::doc_id_set_builder::{DocIdSetBuilder, OwnedDocIdSetBuilderIterator};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::ram_usage_estimator::size_of_string;
use std::fmt::{self, Write};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Finds all indexed points that fall within the specified shape.
///
/// The field must be indexed using [`Geo3DPoint`](super::geo_3d_point::Geo3DPoint).
#[derive(Clone)]
pub struct PointInGeo3DShapeQuery {
  field: String,
  // Cloning a query shares the same immutable geometry across searches.
  shape: Arc<GeoMembershipShapeEnum>,
  shape_bounds: XYZBounds,
  id: Identity,
}

impl PointInGeo3DShapeQuery {
  /// Computes the Cartesian bounds once for all leaves of this query.
  /// Polygon vertices must follow a clockwise or counterclockwise winding.
  pub fn new<F: Into<String>, S: Into<GeoMembershipShapeEnum>>(field: F, shape: S) -> Result<Self> {
    let field = field.into();
    let shape = Arc::new(shape.into());
    let mut shape_bounds = XYZBounds::new();
    shape.get_bounds(&mut shape_bounds)?;
    Ok(Self {
      field,
      shape,
      shape_bounds,
      id: Identity::new(),
    })
  }
}

impl QueryBase for PointInGeo3DShapeQuery {
  type Weight<IRC, SIM>
    = PointInGeo3DShapeWeight
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(&self.field) {
      visitor.visit_leaf(self.into())?;
    }
    Ok(())
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    // A match-all approximation would visit every document. Use the inverted
    // point index in the first pass to find the matching documents directly.
    Ok(PointInGeo3DShapeWeight {
      parent_query: self,
      base: ConstantScoreWeight::new(boost),
      score_mode: *score_mode,
    })
  }

  fn to_string(&self, field: &str) -> Result<String> {
    let mut sb = String::from("PointInGeo3DShapeQuery:");
    if self.field != field {
      sb.push_str(" field=");
      sb.push_str(&self.field);
      sb.push(':');
    }
    write!(sb, " Shape: {}", self.shape)?;
    Ok(sb)
  }
}

/// Intersects each segment's point tree and assigns the same score to every match.
pub struct PointInGeo3DShapeWeight {
  parent_query: PointInGeo3DShapeQuery,
  base: ConstantScoreWeight,
  score_mode: ScoreMode,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for PointInGeo3DShapeWeight
{
  type ScorerSupplier =
    DefaultScorerSupplier<ConstantScoreDisiScorer<OwnedDocIdSetBuilderIterator>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let reader = context.reader();
    let query = &self.parent_query;
    let Some(values) = reader.get_point_values(&query.field)? else {
      return Ok(None);
    };
    let mut result = DocIdSetBuilder::from_point_values(reader.max_doc()?, &values, &query.field)?;
    // Select the shape once per leaf. The visitor borrows the concrete shape for
    // the entire traversal, including both cell comparisons and individual points.
    with_geo_membership_shape!(query.shape.as_ref(), |shape| {
      values.intersect(&mut PointInShapeIntersectVisitor::new(
        &mut result,
        shape,
        &query.shape_bounds,
      )?)
    })?;
    let scorer =
      ConstantScoreScorer::from_disi(self.base.score(), self.score_mode, result.build_iterator()?);
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }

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
    self
      .base
      .explain(scorer, doc, self.parent_query.to_string("")?)
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.parent_query).into()
  }
}

impl<IRC: IndexReaderContext + 'static> SegmentCacheable<IRC> for PointInGeo3DShapeWeight {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl PointInGeo3DShapeQuery {
  /// Returns the name of the field containing indexed 3D points.
  pub fn get_field(&self) -> &str {
    &self.field
  }

  /// Borrows the query shape used for both cell and point tests.
  pub fn get_shape(&self) -> &GeoMembershipShapeEnum {
    &self.shape
  }
}

impl PartialEq for PointInGeo3DShapeQuery {
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field && self.shape == other.shape
  }
}

impl Eq for PointInGeo3DShapeQuery {}

impl Hash for PointInGeo3DShapeQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field.hash(state);
    self.shape.hash(state);
  }
}

impl fmt::Debug for PointInGeo3DShapeQuery {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("PointInGeo3DShapeQuery")
      .field("field", &self.field)
      .field("shape", &self.shape.to_string())
      .finish()
  }
}

impl HasIdentity for PointInGeo3DShapeQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for PointInGeo3DShapeQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(
      (std::mem::size_of::<Self>() + std::mem::size_of_val(self.shape.as_ref())) as i64
        + size_of_string(&self.field),
    )
  }
}
