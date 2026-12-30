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
use crate::core::codecs::mutable_point_tree::MutablePointTree;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::TryIntoInt;
use crate::core::util::array_util::{ArrayUtil, ByteArrayComparator};
use crate::core::util::bkd::bkd_config::BKDConfig;
use crate::core::util::clone::TryClone;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ints_ref::IntsRef;
#[cfg(test)]
use crate::test_framework::core::index::test_intersect_visitor::TestIntersectVisitor;
use std::borrow::Cow;
use std::sync::Arc;

/// Experimental access to indexed numeric points.
///
/// Point indexes use structures such as [k-d trees](https://en.wikipedia.org/wiki/K-d_tree)
/// to accelerate ranges, distances, nearest-neighbor searches and point-in-polygon
/// tests. Text terms normally use an inverted index.
///
/// | Rust value | Point field |
/// | --- | --- |
/// | `i32` | [`IntPoint`](crate::core::document::int_point::IntPoint) |
/// | `i64` | [`LongPoint`](crate::core::document::long_point::LongPoint) |
/// | `f32` | [`FloatPoint`](crate::core::document::float_point::FloatPoint) |
/// | `f64` | [`DoublePoint`](crate::core::document::double_point::DoublePoint) |
/// | Byte sequences | [`BinaryPoint`](crate::core::document::binary_point::BinaryPoint) |
/// | `std::net::IpAddr` | [`InetAddressPoint`](crate::core::document::inet_address_point::InetAddressPoint) |
/// | `num_bigint::BigInt` in the signed 128-bit range | [`BigIntegerPoint`](crate::sandbox::document::big_integer_point::BigIntegerPoint) |
///
/// An `IntPoint` preserves signed ordering from `i32::MIN` through `i32::MAX`.
/// Point fields also provide associated functions to build queries. For example,
/// index 1970 as a year and match the inclusive interval 1960 through 1980.
///
/// ```rust
/// # use rlucene::core::util::error::lucene_error::Result;
/// use rlucene::core::document::{document::Document, int_point::IntPoint};
/// # fn main() -> Result<()> {
/// let mut document = Document::new();
/// document.add(IntPoint::new("year", [1970])?);
/// let query = IntPoint::new_range_query("year", 1960, 1980)?;
/// # let _ = (document, query);
/// # Ok(())
/// # }
/// ```
///
/// Pass the document to `IndexWriter::add_document`, then use
/// `IndexSearcher::search` with the query and a hit limit on the updated index.
///
/// ## Geographic points
///
/// General point fields such as `DoublePoint` support multiple dimensions.
/// [`LatLonPoint`](crate::core::document::lat_lon_point::LatLonPoint) encodes
/// latitude and longitude compactly in two dimensions and supports distance
/// and polygon queries. A three-dimensional representation of a surface point
/// can use x, y and z coordinates without storing altitude.
///
/// For custom shapes, combine one or more numeric dimensions, pack a custom
/// encoding into `BinaryPoint`, or define a field with the required point layout.
pub trait PointValues {
  /// Returns the packed minimum for each indexed dimension, or `None` for an empty field.
  fn get_min_packed_value(&self) -> Result<Option<Cow<'_, [u8]>>>;

  /// Returns the packed maximum for each indexed dimension, or `None` for an empty field.
  fn get_max_packed_value(&self) -> Result<Option<Cow<'_, [u8]>>>;

  /// Returns the number of dimensions stored in each packed point.
  fn get_num_dimensions(&self) -> Result<usize>;

  /// Returns the number of dimensions used to index the points and bound tree cells.
  fn get_num_index_dimensions(&self) -> Result<usize>;
  /// Returns the fixed byte width of each dimension.
  fn get_bytes_per_dimension(&self) -> Result<usize>;

  /// Returns the total number of indexed points across all documents.
  fn size(&self) -> Result<usize>;

  /// Returns the total number of documents that have indexed at least one
  /// point.
  fn get_doc_count(&self) -> Result<i32>;
  type PointTree: PointTree;
  /// Creates a cursor for navigating the point tree of this field.
  fn get_point_tree(&self) -> Result<Self::PointTree>;

  /// Traverses matching cells. Fully contained cells need only supply document IDs.
  /// For crossing leaves the visitor checks the packed values. A document can occur
  /// more than once, and callers must filter deleted documents when necessary.
  fn intersect<V>(&self, visitor: &mut V) -> Result<()>
  where
    V: IntersectVisitor,
  {
    let mut point_tree = self.get_point_tree()?;
    #[cfg(test)]
    let visitor = &mut TestIntersectVisitor::new(visitor);
    intersect_with_point_tree(visitor, &mut point_tree)?;
    debug_assert!(!point_tree.move_to_parent()?);
    Ok(())
  }

  /// Estimates matching points from the cell bounds and subtree sizes. This avoids
  /// decoding individual point values, even at a leaf that crosses the query.
  fn estimate_point_count<V>(&self, visitor: &V) -> Result<i64>
  where
    V: IntersectVisitor,
  {
    let mut point_tree = self.get_point_tree()?;
    let count = estimate_point_count_with_point_tree(visitor, &mut point_tree, i64::MAX)?;
    debug_assert!(!point_tree.move_to_parent()?);
    Ok(count)
  }

  /// Estimates how many documents the visitor would match, converting the estimated
  /// point count to a document count for multivalued fields.
  /// See also [`DocIdSetIterator::cost`].
  fn estimate_doc_count<V>(&self, visitor: &V) -> Result<i64>
  where
    V: IntersectVisitor,
  {
    let estimated_point_count = self.estimate_point_count(visitor)?;
    let doc_count = self.get_doc_count()? as i64;
    let size: i64 = self.size()?.try_convert()?;

    if estimated_point_count >= size {
      // Cap the estimate at the number of documents with points.
      Ok(doc_count)
    } else if size == doc_count || estimated_point_count == 0 {
      // An empty result or a single point per document needs no conversion to a document
      // estimate.
      Ok(estimated_point_count)
    } else {
      // For a multi-valued field, let D be the document count, N the point count
      // and n the estimated matching point count. If a document has N/D points,
      // the probability that none match is approximately ((N - n) / N)^(N/D).
      // Multiply the complement by D to estimate the number of matching documents.
      // This approximation assumes few points per document compared to N.
      // See https://math.stackexchange.com/questions/1175295
      let doc_estimate = (doc_count as f64
        * (1.0
          - ((size - estimated_point_count) as f64 / size as f64)
            .powf(size as f64 / doc_count as f64))) as i64;
      // Truncating a positive fractional estimate must leave at least one candidate.
      Ok(if doc_estimate == 0 { 1 } else { doc_estimate })
    }
  }
}
/// Return the cumulated number of points across all leaves of the given [`IndexReader`].
/// Leaves that do not have points for the given field are ignored.
///
/// See [`PointValues::size`].
pub fn size<IR>(reader: IR, field: &str) -> Result<i64>
where
  IR: IndexReader,
{
  let leaves = reader.get_context()?;
  let leaves = leaves.leaves()?;
  let mut size = 0_i64;

  for leaf in leaves.iter() {
    if let Some(values) = leaf.reader().get_point_values(field)? {
      let v: i64 = values.size()?.try_convert()?;
      size += v;
    }
  }

  Ok(size)
}

/// Return the cumulated number of docs that have points across all leaves of the given
/// [`IndexReader`].
/// Leaves that do not have points for the given field are ignored.
///
/// See [`PointValues::get_doc_count`].
pub fn get_doc_count<IR>(reader: IR, field: &str) -> Result<i32>
where
  IR: IndexReader,
{
  let leaves = reader.get_context()?;
  let leaves = leaves.leaves()?;
  let mut count = 0;

  for leaf in leaves.iter() {
    if let Some(values) = leaf.reader().get_point_values(field)? {
      count += values.get_doc_count()?;
    }
  }

  Ok(count)
}

/// Combines the packed minima of the available leaves independently for each
/// indexed dimension. The resulting corner need not be an indexed point. Returns
/// `None` if no leaf supplies a minimum. See [`PointValues::get_min_packed_value`].
pub fn get_min_packed_value<IR>(reader: IR, field: &str) -> Result<Option<Vec<u8>>>
where
  IR: IndexReader,
{
  let leaves = reader.get_context()?;
  let leaves = leaves.leaves()?;
  let mut min_value = None;

  for leaf in leaves.iter() {
    let values = match leaf.reader().get_point_values(field)? {
      Some(v) => v,
      None => continue,
    };

    let leaf_min_value = match values.get_min_packed_value()? {
      Some(v) => v,
      None => continue,
    };

    let min_value_ref = match min_value.as_mut() {
      Some(min_value) => min_value,
      None => {
        min_value = Some(leaf_min_value.into_owned());
        continue;
      },
    };

    let num_dimensions = values.get_num_index_dimensions()?;
    let num_bytes_per_dimension = values.get_bytes_per_dimension()?;
    let comparator = ArrayUtil::get_unsigned_comparator(num_bytes_per_dimension);
    for i in 0..num_dimensions {
      let offset = i * num_bytes_per_dimension;
      if comparator.compare(&leaf_min_value, offset, min_value_ref, offset) < 0 {
        let copy_source = &leaf_min_value[offset..offset + num_bytes_per_dimension];
        min_value_ref[offset..][..copy_source.len()].copy_from_slice(copy_source);
      }
    }
  }

  Ok(min_value)
}
/// Combines the packed maxima of the available leaves independently for each
/// indexed dimension. The resulting corner need not be an indexed point. Returns
/// `None` if no leaf supplies a maximum. See [`PointValues::get_max_packed_value`].
pub fn get_max_packed_value<IR>(reader: IR, field: &str) -> Result<Option<Vec<u8>>>
where
  IR: IndexReader,
{
  let ctx = reader.get_context()?;
  let leaves = ctx.leaves()?;
  let mut max_value: Option<Vec<u8>> = None;

  for leaf in leaves.iter() {
    let values = match leaf.reader().get_point_values(field)? {
      Some(v) => v,
      None => continue,
    };

    let leaf_max_value = match values.get_max_packed_value()? {
      Some(v) => v,
      None => continue,
    };

    let max_value_ref = match max_value.as_mut() {
      Some(max_value) => max_value,
      None => {
        max_value = Some(leaf_max_value.into_owned());
        continue;
      },
    };

    let num_dimensions = values.get_num_index_dimensions()?;
    let num_bytes_per_dimension = values.get_bytes_per_dimension()?;
    let comparator = ArrayUtil::get_unsigned_comparator(num_bytes_per_dimension);

    for dim in 0..num_dimensions {
      let offset = dim * num_bytes_per_dimension;
      if comparator.compare(&leaf_max_value, offset, max_value_ref, offset) > 0 {
        let copy_source = &leaf_max_value[offset..offset + num_bytes_per_dimension];
        max_value_ref[offset..][..copy_source.len()].copy_from_slice(copy_source);
      }
    }
  }

  Ok(max_value)
}

/// Tests whether the estimated matching point count reaches `upper_bound`.
/// Stops visiting siblings once the accumulated estimate reaches that bound.
pub(crate) fn is_estimated_point_count_greater_than_or_equal_to<V, T>(
  visitor: &V,
  point_tree: &mut T,
  upper_bound: i64,
) -> Result<bool>
where
  V: IntersectVisitor,
  T: PointTree,
{
  Ok(estimate_point_count_with_point_tree(visitor, point_tree, upper_bound)? >= upper_bound)
}
fn intersect_with_point_tree<V, T>(visitor: &mut V, point_tree: &mut T) -> Result<()>
where
  V: IntersectVisitor,
  T: PointTree,
{
  let relation = visitor.compare(
    point_tree.get_min_packed_value()?.as_ref(),
    point_tree.get_max_packed_value()?.as_ref(),
  )?;

  match relation {
    Relation::CellOutsideQuery => {
      // Prune this disjoint subtree.
    },
    Relation::CellInsideQuery => {
      // Every point qualifies. Visit the document IDs without decoding values.
      point_tree.visit_doc_ids(visitor)?;
    },
    Relation::CellCrossesQuery => {
      // The cell overlaps the boundary or contains the query. Refine the test
      // using the child bounds when available.
      if point_tree.move_to_child()? {
        loop {
          intersect_with_point_tree(visitor, point_tree)?;
          if !point_tree.move_to_sibling()? {
            break;
          }
        }
        point_tree.move_to_parent()?;
      } else {
        // At a crossing leaf, let the visitor test individual packed values.
        point_tree.visit_doc_values(visitor)?;
      }
    },
  }

  Ok(())
}

fn estimate_point_count_with_point_tree<V, T>(
  visitor: &V,
  point_tree: &mut T,
  upper_bound: i64,
) -> Result<i64>
where
  V: IntersectVisitor,
  T: PointTree,
{
  let relation = visitor.compare(
    point_tree.get_min_packed_value()?.as_ref(),
    point_tree.get_max_packed_value()?.as_ref(),
  )?;

  match relation {
    Relation::CellOutsideQuery => {
      // A disjoint subtree contributes nothing.
      Ok(0)
    },
    Relation::CellInsideQuery => {
      // Use the subtree size without descending further.
      Ok(point_tree.size()?.try_convert()?)
    },
    Relation::CellCrossesQuery => {
      // Pass each child only the remaining budget. Return to this node even
      // when the estimate reaches the cutoff before the last child.
      if point_tree.move_to_child()? {
        let mut cost = 0;
        loop {
          cost += estimate_point_count_with_point_tree(visitor, point_tree, upper_bound - cost)?;
          if cost >= upper_bound || !point_tree.move_to_sibling()? {
            break;
          }
        }
        point_tree.move_to_parent()?;
        Ok(cost)
      } else {
        // Estimate half of a crossing leaf’s points, rounding up.
        let v: i64 = point_tree.size()?.try_convert()?;
        Ok((v + 1) / 2)
      }
    },
  }
}

/// Used by `intersect` to check how each recursive cell corresponds to the
/// query.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Relation {
  /// Return this if the query fully contains the cell.
  CellInsideQuery,
  /// Return this if the cell and query do not overlap.
  CellOutsideQuery,
  /// Use this when the cell may contain both matches and nonmatches, including
  /// when the query lies entirely inside the cell.
  CellCrossesQuery,
}
impl Relation {
  pub fn ordinal(&self) -> i32 {
    match self {
      Relation::CellInsideQuery => 0,
      Relation::CellOutsideQuery => 1,
      Relation::CellCrossesQuery => 2,
    }
  }
}
/// A cursor over a point tree. The default navigation, bounds, size and visitation
/// methods return errors. Implementations supply the operations their readers support.
pub trait PointTree: TryClone {
  /// Concrete mutable capability exposed by this tree.
  type MutablePointTree: MutablePointTree;

  /// Move to the first child node and return `true` upon success.
  /// Returns `false` for leaf nodes and `true` otherwise.
  fn move_to_child(&mut self) -> Result<bool> {
    Err(LuceneError::need_implemented("move_to_child not implement"))
  }

  /// Move to the next sibling node and return `true` upon success.
  /// Returns `false` if the current node has no more siblings.
  fn move_to_sibling(&mut self) -> Result<bool> {
    Err(LuceneError::need_implemented(
      "move_to_sibling not implement",
    ))
  }

  /// Move to the parent node and return `true` upon success.
  /// Returns `false` for the root node and `true` otherwise.
  fn move_to_parent(&mut self) -> Result<bool> {
    Err(LuceneError::need_implemented(
      "move_to_parent not implement",
    ))
  }

  /// Returns the packed lower bounds of the current cell.
  fn get_min_packed_value(&self) -> Result<Cow<'_, [u8]>> {
    Err(LuceneError::need_implemented(
      "get_min_packed_value not implement",
    ))
  }

  /// Returns the packed upper bounds of the current cell.
  fn get_max_packed_value(&self) -> Result<Cow<'_, [u8]>> {
    Err(LuceneError::need_implemented(
      "get_max_packed_value not implement",
    ))
  }

  /// Return the number of points below the current node.
  fn size(&self) -> Result<usize> {
    Err(LuceneError::need_implemented("size not implement"))
  }

  /// Visits document IDs in the current subtree without requiring packed values.
  fn visit_doc_ids<IV>(&mut self, _visitor: &mut IV) -> Result<()>
  where
    IV: IntersectVisitor,
  {
    Err(LuceneError::need_implemented("visit_doc_ids not implement"))
  }

  /// Visits document IDs and packed values in the current subtree.
  fn visit_doc_values<IV>(&mut self, _visitor: &mut IV) -> Result<()>
  where
    IV: IntersectVisitor,
  {
    Err(LuceneError::need_implemented(
      "visit_doc_values not implement",
    ))
  }

  /// Select the mutable capability of this already acquired tree.
  ///
  /// Move the existing tree into the appropriate enum variant. This conversion
  /// must never fetch another tree, allocate, clone, visit points or invoke
  /// user callbacks.
  /// Mutable trees return `PointTreeEnum::Mutable(self)` with `Self` as their
  /// associated mutable type. Wrappers preserve their own exposed capability.
  fn into_mutable(self) -> PointTreeEnum<Self::MutablePointTree, Self>
  where
    Self: Sized,
  {
    PointTreeEnum::Other(self)
  }
}
/// Guides traversal of a [`PointTree`] and receives candidate documents and values.
pub trait IntersectVisitor {
  /// Accepts a document ID without checking its point value when a cell is fully
  /// contained in the query. The same document can have several matching points.
  fn visit(&mut self, doc_id: i32) -> Result<()>;

  /// Visits a batch of matching IDs. The default calls [`Self::visit`] for each ID
  /// until the supplied [`DocIdSetIterator`] is exhausted.
  fn visit_with_iterator<I>(&mut self, iterator: &mut I) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    loop {
      let doc_id = iterator.next_doc()?;
      if doc_id == NO_MORE_DOCS {
        break;
      }
      self.visit(doc_id)?;
    }
    Ok(())
  }

  /// Visits a batch of matching IDs from an [`IntsRef`]. The default walks only
  /// the specified offset and length. Implementations may process the slice in bulk.
  fn visit_with_ints_ref(&mut self, ints_ref: &IntsRef<Vec<i32>>) -> Result<()> {
    self.default_visit_with_ints_ref(ints_ref)
  }
  fn default_visit_with_ints_ref(&mut self, ints_ref: &IntsRef<Vec<i32>>) -> Result<()> {
    (ints_ref.offset..ints_ref.offset + ints_ref.length)
      .try_for_each(|i| self.visit(ints_ref.ints[i]))
  }

  /// Called for all documents in a leaf cell that crosses the query.
  /// The consumer should scrutinize the `packed_value` to decide whether to
  /// accept it. In the 1D case, values are visited in increasing order,
  /// and in the case of ties, in increasing doc ID order.
  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()>;

  /// Tests several documents sharing a packed value. The default calls
  /// [`Self::visit_with_packed_value`] for each document. The iterator is borrowed
  /// for this call so the producer can reuse it afterward.
  fn visit_iterator_with_packed_value<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    self.default_visit_iterator_with_packed_value_(iterator, packed_value)
  }
  fn default_visit_iterator_with_packed_value_<I>(
    &mut self,
    iterator: &mut I,
    packed_value: &[u8],
  ) -> Result<()>
  where
    I: DocIdSetIterator,
  {
    loop {
      let doc_id = iterator.next_doc()?;
      if doc_id == NO_MORE_DOCS {
        break;
      }
      self.visit_with_packed_value(doc_id, packed_value)?;
    }
    Ok(())
  }

  /// Classifies the current cell, including a leaf, to decide whether to skip it,
  /// accept its document IDs or inspect it more closely.
  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation>;

  /// Gives a capacity hint for upcoming visits. The default does nothing.
  fn grow(&mut self, _count: usize) -> Result<()> {
    Ok(())
  }
}

/// Maximum number of bytes in one point dimension.
pub const MAX_NUM_BYTES: usize = 16;
/// Maximum number of dimensions stored in a point.
pub const MAX_DIMENSIONS: usize = BKDConfig::MAX_DIMS;
/// Maximum number of point dimensions used for indexing.
pub const MAX_INDEX_DIMENSIONS: usize = BKDConfig::MAX_INDEX_DIMS;

pub enum PointTreeEnum<M, O> {
  Mutable(M),
  Other(O),
}

impl<M, O> TryClone for PointTreeEnum<M, O>
where
  M: MutablePointTree,
  O: PointTree,
{
  fn try_clone(&self) -> Result<Self>
  where
    Self: Sized,
  {
    match self {
      PointTreeEnum::Mutable(mpt) => Ok(PointTreeEnum::Mutable(mpt.try_clone()?)),
      PointTreeEnum::Other(pt) => Ok(PointTreeEnum::Other(pt.try_clone()?)),
    }
  }
}

impl<M, O> PointTree for PointTreeEnum<M, O>
where
  M: MutablePointTree,
  O: PointTree,
{
  type MutablePointTree = M;

  fn into_mutable(self) -> PointTreeEnum<Self::MutablePointTree, Self> {
    match self {
      Self::Mutable(tree) => PointTreeEnum::Mutable(tree),
      Self::Other(tree) => PointTreeEnum::Other(Self::Other(tree)),
    }
  }

  fn move_to_child(&mut self) -> Result<bool> {
    match self {
      PointTreeEnum::Mutable(mpt) => mpt.move_to_child(),
      PointTreeEnum::Other(pt) => pt.move_to_child(),
    }
  }

  fn move_to_sibling(&mut self) -> Result<bool> {
    match self {
      PointTreeEnum::Mutable(mpt) => mpt.move_to_sibling(),
      PointTreeEnum::Other(pt) => pt.move_to_sibling(),
    }
  }

  fn move_to_parent(&mut self) -> Result<bool> {
    match self {
      PointTreeEnum::Mutable(mpt) => mpt.move_to_parent(),
      PointTreeEnum::Other(pt) => pt.move_to_parent(),
    }
  }

  fn get_min_packed_value(&self) -> Result<Cow<'_, [u8]>> {
    match self {
      PointTreeEnum::Mutable(mpt) => mpt.get_min_packed_value(),
      PointTreeEnum::Other(pt) => pt.get_min_packed_value(),
    }
  }

  fn get_max_packed_value(&self) -> Result<Cow<'_, [u8]>> {
    match self {
      PointTreeEnum::Mutable(mpt) => mpt.get_max_packed_value(),
      PointTreeEnum::Other(pt) => pt.get_max_packed_value(),
    }
  }

  fn size(&self) -> Result<usize> {
    match self {
      PointTreeEnum::Mutable(mpt) => mpt.size(),
      PointTreeEnum::Other(pt) => pt.size(),
    }
  }

  fn visit_doc_ids<IV>(&mut self, _visitor: &mut IV) -> Result<()>
  where
    IV: IntersectVisitor,
  {
    match self {
      PointTreeEnum::Mutable(mpt) => mpt.visit_doc_ids(_visitor),
      PointTreeEnum::Other(pt) => pt.visit_doc_ids(_visitor),
    }
  }

  fn visit_doc_values<IV>(&mut self, _visitor: &mut IV) -> Result<()>
  where
    IV: IntersectVisitor,
  {
    match self {
      PointTreeEnum::Mutable(mpt) => mpt.visit_doc_values(_visitor),
      PointTreeEnum::Other(pt) => pt.visit_doc_values(_visitor),
    }
  }
}

pub enum PointTreeEnum2<A, B> {
  A(A),
  B(B),
}

impl<A, B> TryClone for PointTreeEnum2<A, B>
where
  A: PointTree,
  B: PointTree,
{
  fn try_clone(&self) -> Result<Self>
  where
    Self: Sized,
  {
    match self {
      PointTreeEnum2::A(tree) => Ok(PointTreeEnum2::A(tree.try_clone()?)),
      PointTreeEnum2::B(tree) => Ok(PointTreeEnum2::B(tree.try_clone()?)),
    }
  }
}

impl<A, B> PointTree for PointTreeEnum2<A, B>
where
  A: PointTree,
  B: PointTree,
{
  type MutablePointTree =
    crate::core::codecs::dummy::dummy_mutable_point_tree::DummyMutablePointTree;

  fn move_to_child(&mut self) -> Result<bool> {
    match self {
      PointTreeEnum2::A(tree) => tree.move_to_child(),
      PointTreeEnum2::B(tree) => tree.move_to_child(),
    }
  }

  fn move_to_sibling(&mut self) -> Result<bool> {
    match self {
      PointTreeEnum2::A(tree) => tree.move_to_sibling(),
      PointTreeEnum2::B(tree) => tree.move_to_sibling(),
    }
  }

  fn move_to_parent(&mut self) -> Result<bool> {
    match self {
      PointTreeEnum2::A(tree) => tree.move_to_parent(),
      PointTreeEnum2::B(tree) => tree.move_to_parent(),
    }
  }

  fn get_min_packed_value(&self) -> Result<Cow<'_, [u8]>> {
    match self {
      PointTreeEnum2::A(tree) => tree.get_min_packed_value(),
      PointTreeEnum2::B(tree) => tree.get_min_packed_value(),
    }
  }

  fn get_max_packed_value(&self) -> Result<Cow<'_, [u8]>> {
    match self {
      PointTreeEnum2::A(tree) => tree.get_max_packed_value(),
      PointTreeEnum2::B(tree) => tree.get_max_packed_value(),
    }
  }

  fn size(&self) -> Result<usize> {
    match self {
      PointTreeEnum2::A(tree) => tree.size(),
      PointTreeEnum2::B(tree) => tree.size(),
    }
  }

  fn visit_doc_ids<IV>(&mut self, visitor: &mut IV) -> Result<()>
  where
    IV: IntersectVisitor,
  {
    match self {
      PointTreeEnum2::A(tree) => tree.visit_doc_ids(visitor),
      PointTreeEnum2::B(tree) => tree.visit_doc_ids(visitor),
    }
  }

  fn visit_doc_values<IV>(&mut self, visitor: &mut IV) -> Result<()>
  where
    IV: IntersectVisitor,
  {
    match self {
      PointTreeEnum2::A(tree) => tree.visit_doc_values(visitor),
      PointTreeEnum2::B(tree) => tree.visit_doc_values(visitor),
    }
  }
}

impl<T> PointValues for Arc<T>
where
  T: PointValues,
{
  fn get_min_packed_value(&self) -> Result<Option<Cow<'_, [u8]>>> {
    (**self).get_min_packed_value()
  }

  fn get_max_packed_value(&self) -> Result<Option<Cow<'_, [u8]>>> {
    (**self).get_max_packed_value()
  }

  fn get_num_dimensions(&self) -> Result<usize> {
    (**self).get_num_dimensions()
  }

  fn get_num_index_dimensions(&self) -> Result<usize> {
    (**self).get_num_index_dimensions()
  }

  fn get_bytes_per_dimension(&self) -> Result<usize> {
    (**self).get_bytes_per_dimension()
  }

  fn size(&self) -> Result<usize> {
    (**self).size()
  }

  fn get_doc_count(&self) -> Result<i32> {
    (**self).get_doc_count()
  }

  type PointTree = T::PointTree;

  fn get_point_tree(&self) -> Result<Self::PointTree> {
    (**self).get_point_tree()
  }

  fn intersect<V>(&self, visitor: &mut V) -> Result<()>
  where
    V: IntersectVisitor,
  {
    (**self).intersect(visitor)
  }

  fn estimate_point_count<V>(&self, visitor: &V) -> Result<i64>
  where
    V: IntersectVisitor,
  {
    (**self).estimate_point_count(visitor)
  }

  fn estimate_doc_count<V>(&self, visitor: &V) -> Result<i64>
  where
    V: IntersectVisitor,
  {
    (**self).estimate_doc_count(visitor)
  }
}
