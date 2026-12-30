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
use crate::core::index::doc_values::{DocValues, Numeric, SortedNumeric};
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::point_values::{
  IntersectVisitor, PointValues, Relation, is_estimated_point_count_greater_than_or_equal_to,
};
use crate::core::search::doc_id_set_iterator::{AllDISI, DocIdSetIterator, DocIdSetIteratorEnum3};
use crate::core::search::pruning::Pruning;
use crate::core::search::sort_field::SortFieldType;
use crate::core::search::sorted_numeric_selector::{
  SortedNumericSelector, SortedNumericSelectorType, SortedNumericSelectorWrap,
};
use crate::core::util::ToInt;
use crate::core::util::doc_id_set_builder::{DocIdSetBuilder, OwnedDocIdSetBuilderIterator};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};

// Keep both limits powers of two so sampling can use a bit mask.
const MIN_SKIP_INTERVAL: i32 = 32;
const MAX_SKIP_INTERVAL: i32 = 8192;
/// Shared numeric comparator state for skipping noncompetitive documents.
///
/// The configured field name identifies both the doc values used for
/// sorting and the points used to skip documents. Disable skipping when
/// sorting by a computed value that differs from the indexed points.
#[derive(Default)]
pub struct NumericComparator<V> {
  pub(crate) field: String,
  pub(crate) selector: Option<(SortedNumericSelectorType, SortFieldType)>,
  missing_value_as_long: i64,
  pub(crate) reverse: bool,
  bytes_count: usize, // how many bytes are used to encode this number
  pub(crate) missing_value: V,
  pub(crate) top_value_set: bool,
  pub(crate) single_sort: bool, // true if sort is based on a single sort field
  pub(crate) hits_threshold_reached: bool,
  pub(crate) queue_full: bool,
  pub(crate) pruning: Pruning,
}

impl<V> NumericComparator<V> {
  pub fn new<FName>(
    field: FName,
    missing_value: V,
    reverse: bool,
    pruning: Pruning,
    bytes_count: usize,
    missing_value_as_long: i64,
  ) -> Self
  where
    FName: Into<String>,
  {
    let field = field.into();
    Self {
      field,
      selector: None,
      missing_value_as_long,
      reverse,
      bytes_count,
      missing_value,
      top_value_set: false,
      single_sort: false,
      hits_threshold_reached: false,
      queue_full: false,
      pruning,
    }
  }
  /// Retrieves numeric doc values for this field on one leaf, applying the
  /// configured selector to sorted numeric values when needed. Propagates
  /// reader errors. Point-based skipping is safe only when points and doc
  /// values encode the same values for each document.
  pub(crate) fn get_numeric_doc_values<LR: LeafReader>(
    &self,
    reader: Option<&LR>,
  ) -> Result<NumericLeafComparatorDocValues<LR>> {
    let reader =
      reader.ok_or_else(|| LuceneError::illegal_state("skip doc values are not initialized"))?;
    match self.selector {
      Some((selector, type_)) => Ok(NumericLeafComparatorDocValues::A(
        SortedNumericSelector::wrap(
          DocValues::get_sorted_numeric(reader, &self.field)?,
          selector,
          type_,
        )?,
      )),
      None => Ok(NumericLeafComparatorDocValues::B(DocValues::get_numeric(
        reader,
        &self.field,
      )?)),
    }
  }

  // Provides the same on-demand lookup for changes to the scorer, queue bottom or hit
  // threshold.
  pub(crate) fn doc_values_supplier<LR: LeafReader>(
    reader: Option<&LR>,
  ) -> impl FnOnce(&Self) -> Result<NumericLeafComparatorDocValues<LR>> {
    move |comparator| comparator.get_numeric_doc_values(reader)
  }

  fn get_point_values<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<Option<LR::PointValues>> {
    let field = &self.field;

    let point_values = if self.pruning != Pruning::None {
      context.reader().get_point_values(field)?
    } else {
      None
    };

    if point_values.is_some() {
      if let Some(info) = context
        .reader()
        .get_field_infos()?
        .field_info_by_name(field)?
      {
        if info.get_point_dimension_count() == 0 {
          return Err(LuceneError::illegal_state(format!(
            "Field {} doesn't index points according to FieldInfos yet returns non-null PointValues",
            field
          )));
        } else if info.get_point_dimension_count() > 1 {
          return Err(LuceneError::illegal_argument(format!(
            "Field {} is indexed with multiple dimensions, sorting is not supported",
            field
          )));
        } else if info.get_point_num_bytes() != self.bytes_count {
          return Err(LuceneError::illegal_argument(format!(
            "Field {} is indexed with {} bytes per dimension, but expected {}",
            field,
            info.get_point_num_bytes(),
            self.bytes_count
          )));
        }
      } else {
        return Err(LuceneError::illegal_state(format!(
          "Field {} has no FieldInfo but returned non-null PointValues",
          field
        )));
      }
    }
    Ok(point_values)
  }

  pub(crate) fn set_top_value(&mut self) {
    self.top_value_set = true;
  }
  pub(crate) fn set_single_sort(&mut self) {
    self.single_sort = true;
  }

  pub(crate) fn disable_skipping(&mut self) {
    self.pruning = Pruning::None;
  }
}

// Keep separate cursors for comparison and skipping. Use the supplied pair together.
// Otherwise defer opening the second cursor when a cloned reader is available and
// open it immediately when the context cannot supply one.
macro_rules! prepare_numeric_doc_values {
  ($parent:expr, $context:expr, $doc_values:expr, $candidate:expr) => {{
    match ($doc_values, $candidate) {
      (Some(doc_value), Some(candidate)) => (doc_value, Some(candidate), None),
      (None, None) => {
        let doc_value = ($parent).get_numeric_doc_values(Some(($context).reader()))?;
        let context_reader = ($context).clone_reader();
        let candidate = if context_reader.is_none() {
          Some(($parent).get_numeric_doc_values(Some(($context).reader()))?)
        } else {
          None
        };
        (doc_value, candidate, context_reader)
      },
      _ => {
        return Err(
          $crate::core::util::error::lucene_error::LuceneError::illegal_state(
            "doc_values and candidate must be both Some or None",
          ),
        );
      },
    }
  }};
}
pub(crate) use prepare_numeric_doc_values;

// Keep the scorer type at the leaf boundary. A cached cost must skip even the cost() call.
macro_rules! set_numeric_scorer {
  ($leaf:ident, $scorer:ident, $comparator:ident) => {{
    if $leaf.base.iterator_cost == -1 {
      $leaf.base.set_scorer(
        $scorer.cost(),
        $comparator.bottom,
        $comparator.top_value,
        &mut $comparator.base,
        $crate::core::search::comparators::numeric_comparator::NumericComparator::doc_values_supplier(
          $leaf.context_reader.as_ref(),
        ),
      )
    } else {
      Ok(())
    }
  }};
}
pub(super) use set_numeric_scorer;

/// Compares numeric values on one leaf and maintains a competitive iterator
/// that can skip documents using indexed points.
#[allow(clippy::type_complexity)]
pub struct NumericLeafComparator<PV, N, T, C = N>
where
  PV: PointValues,
  T: ToLong,
{
  pub(crate) doc_values: N,
  point_values: Option<PV>,
  // Only competitive-range rebuilds need this cursor.
  point_tree: Option<Box<PV::PointTree>>,
  // Whether this leaf has compatible points and pruning is enabled.
  enable_skipping: bool,
  max_doc: i32,
  // The top value is set before creating a leaf comparator and stays fixed.
  leaf_top_set: bool,
  min_value_as_long: i64,
  max_value_as_long: i64,
  competitive_iterator: Option<CompetitiveIterator<CompetitiveIteratorType<Box<C>>>>,
  pub(super) iterator_cost: i64,
  max_doc_visited: i32,
  update_counter: i32,
  current_skip_interval: i32,
  // Count failed rebuild attempts before increasing the sampling interval.
  try_update_fail_count: i32,
  // Separate cursor for skipping. It may be supplied explicitly or opened eagerly when
  // the leaf reader cannot be retained for a later lookup.
  skip_doc_values: Option<Box<C>>,
  convert: T,
}
impl<PV, N, T, C> NumericLeafComparator<PV, N, T, C>
where
  PV: PointValues,
  C: NumericDocValues,
  T: ToLong,
{
  pub fn new<LR>(
    context: &LeafReaderContext<LR>,
    parent: &mut NumericComparator<T::V>,
    doc_values: N,
    candidate: C,
    v_to_long: T,
    top: T::V,
  ) -> Result<Self>
  where
    LR: LeafReader<PointValues = PV>,
  {
    Self::with_candidate(context, parent, doc_values, Some(candidate), v_to_long, top)
  }

  pub(crate) fn with_candidate<LR>(
    context: &LeafReaderContext<LR>,
    parent: &mut NumericComparator<T::V>,
    doc_values: N,
    candidate: Option<C>,
    v_to_long: T,
    top: T::V,
  ) -> Result<Self>
  where
    LR: LeafReader<PointValues = PV>,
  {
    let point_values = parent.get_point_values(context)?;
    // Pruning needs indexed points with one dimension of the expected byte width.
    let (enable_skipping, max_doc, competitive_iterator) = if point_values.is_some() {
      let max_doc = context.reader().max_doc()?;
      let competitive_iterator = Some(CompetitiveIterator::new(CompetitiveIteratorType::A(
        AllDISI::new(max_doc),
      )));
      (true, max_doc, competitive_iterator)
    } else {
      (false, 0, None)
    };

    let mut v = Self {
      doc_values,
      point_values,
      // Open the point tree only if skipping actually needs it.
      point_tree: None,
      enable_skipping,
      max_doc,
      leaf_top_set: parent.top_value_set,
      min_value_as_long: i64::MIN,
      max_value_as_long: i64::MAX,
      competitive_iterator,
      iterator_cost: -1,
      max_doc_visited: -1,
      update_counter: 0,
      current_skip_interval: MIN_SKIP_INTERVAL,
      try_update_fail_count: 0,
      skip_doc_values: candidate.map(Box::new),
      convert: v_to_long,
    };
    if v.point_values.is_some() && v.leaf_top_set {
      v.encode_top(top, parent);
    }
    Ok(v)
  }
  // Narrow the competitive iterator once the hit threshold has been reached and either
  // the previous page’s last value or a full queue supplies a bound.
  fn update_competitive_iterator(
    &mut self,
    bottom: T::V,
    top: T::V,
    comparator: &mut NumericComparator<T::V>,
    open_doc_values: impl FnOnce(&NumericComparator<T::V>) -> Result<C>,
  ) -> Result<()> {
    if !self.enable_skipping
      || !comparator.hits_threshold_reached
      || (!self.leaf_top_set && !comparator.queue_full)
    {
      return Ok(());
    }
    debug_assert!(self.point_values.is_some());
    // Check whether missing points could still produce a competitive hit.
    if let Some(ref pv) = self.point_values
      && pv.get_doc_count()? < self.max_doc
      && self.is_missing_value_competitive(bottom, top, comparator)
    {
      return Ok(()); // A point-only iterator would omit competitive missing values.
    }

    self.update_counter += 1;

    // Check every eligible update through 256. Then sample the last update of each
    // power-of-two interval.
    if self.update_counter > 256
      && (self.update_counter & (self.current_skip_interval - 1)) != self.current_skip_interval - 1
    {
      return Ok(());
    }

    self.rebuild_competitive_iterator(bottom, comparator, open_doc_values)
  }

  // Rebuild only after the per-hit checks and sampling decision.
  #[inline(never)]
  fn rebuild_competitive_iterator(
    &mut self,
    bottom: T::V,
    comparator: &mut NumericComparator<T::V>,
    open_doc_values: impl FnOnce(&NumericComparator<T::V>) -> Result<C>,
  ) -> Result<()> {
    if comparator.queue_full {
      self.encode_bottom(bottom, comparator);
    }

    let mut visitor = IntersectVisitorImpl::new(
      DocIdSetBuilder::new(self.max_doc),
      self.max_doc_visited,
      self.min_value_as_long,
      self.max_value_as_long,
      &self.convert,
    );

    let points = self
      .point_values
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("point_values is not initialized"))?;
    let threshold = ((self.iterator_cost as u64) >> 3) as i64;
    // The root bounds are already available without constructing a tree cursor.
    // A zero estimate still fails the selectivity check when the threshold is zero.
    let outside = if self.point_tree.is_none()
      && threshold > 0
      && let (Some(min), Some(max)) = (
        points.get_min_packed_value()?,
        points.get_max_packed_value()?,
      ) {
      visitor.compare(&min, &max)? == Relation::CellOutsideQuery
    } else {
      false
    };
    if !outside {
      if self.point_tree.is_none() {
        self.point_tree = Some(Box::new(points.get_point_tree()?));
      }
      let point_tree = self
        .point_tree
        .as_deref_mut()
        .ok_or_else(|| LuceneError::illegal_state("point tree is not initialized"))?;
      if is_estimated_point_count_greater_than_or_equal_to(&visitor, point_tree, threshold)? {
        // Materialize only if the estimated point count is strictly below one eighth
        // of the current cost, rounded down. Equality also fails the test.
        self.update_skip_interval(false);

        let pv = self
          .point_values
          .as_ref()
          .ok_or_else(|| LuceneError::illegal_state("point values are not initialized"))?;
        if (pv.get_doc_count()? as i64) < self.iterator_cost {
          // If fewer documents have points than the current cost, drive iteration with
          // the DocValues cursor instead. Reuse its box or open it on demand.
          let skip_doc_values = match self.skip_doc_values.take() {
            Some(doc_values) => doc_values,
            None => Box::new(open_doc_values(comparator)?),
          };
          self.competitive_iterator = Some(CompetitiveIterator::new(CompetitiveIteratorType::B(
            skip_doc_values,
          )));

          self.iterator_cost = pv.get_doc_count()? as i64
        }
        return Ok(());
      }
      points.intersect(&mut visitor)?;
    }

    let it = visitor.result.build_iterator()?;
    self.iterator_cost = it.cost()?;
    self.competitive_iterator = Some(CompetitiveIterator::new(CompetitiveIteratorType::C(it)));
    self.update_skip_interval(true);
    Ok(())
  }
  // After sampling begins, halve the interval on success. Double it only on the fourth
  // consecutive failure, keeping the result within the configured bounds.
  fn update_skip_interval(&mut self, success: bool) {
    if self.update_counter > 256 {
      if success {
        self.current_skip_interval = (self.current_skip_interval / 2).max(MIN_SKIP_INTERVAL);
        self.try_update_fail_count = 0;
      } else if self.try_update_fail_count >= 3 {
        self.current_skip_interval = (self.current_skip_interval * 2).min(MAX_SKIP_INTERVAL);
        self.try_update_fail_count = 0;
      } else {
        self.try_update_fail_count += 1;
      }
    }
  }
  /// Turns the queue bottom into an inclusive bound in sortable `i64` space. With ascending
  /// order and `Pruning::GreaterThanOrEqualTo`, a bottom of 5 limits values to
  /// `[i64::MIN, 4]`. At an integer extreme, keep the bound to avoid overflow.
  fn encode_bottom(&mut self, bottom: T::V, comparator: &mut NumericComparator<T::V>) {
    if !comparator.reverse {
      // Ascending order limits the largest competitive value.
      self.max_value_as_long = self.convert.value_to_long(bottom);
      if comparator.pruning == Pruning::GreaterThanOrEqualTo && self.max_value_as_long != i64::MIN {
        self.max_value_as_long -= 1;
      }
    } else {
      // Descending order limits the smallest competitive value.
      self.min_value_as_long = self.convert.value_to_long(bottom);
      if comparator.pruning == Pruning::GreaterThanOrEqualTo && self.min_value_as_long != i64::MAX {
        self.min_value_as_long += 1;
      }
    }
  }
  /// Encodes the previous page’s last value at leaf creation. For a single ascending sort
  /// with a full queue and `Pruning::GreaterThanOrEqualTo`, an encoded top of 3 limits
  /// candidates to `[4, i64::MAX]`. Keep ties when later comparators may decide them.
  fn encode_top(&mut self, top: T::V, comparator: &mut NumericComparator<T::V>) {
    if !comparator.reverse {
      self.min_value_as_long = self.convert.value_to_long(top);
      if comparator.single_sort
        && comparator.pruning == Pruning::GreaterThanOrEqualTo
        && comparator.queue_full
        && self.min_value_as_long != i64::MAX
      {
        self.min_value_as_long += 1;
      }
    } else {
      // In descending order the previous page sets an upper bound.
      self.max_value_as_long = self.convert.value_to_long(top);
      if comparator.single_sort
        && comparator.pruning == Pruning::GreaterThanOrEqualTo
        && comparator.queue_full
        && self.max_value_as_long != i64::MIN
      {
        self.max_value_as_long -= 1;
      }
    }
  }
  #[allow(clippy::collapsible_else_if)]
  fn is_missing_value_competitive(
    &self,
    bottom: T::V,
    top: T::V,
    comparator: &mut NumericComparator<T::V>,
  ) -> bool {
    // With a full queue, compare against `bottom` first. If competitive, check `top`.
    if comparator.queue_full {
      let result = comparator
        .missing_value_as_long
        .cmp(&self.convert.value_to_long(bottom))
        .to_int();
      // A missing value competes if it is above `bottom` in descending order or below `bottom`
      // in ascending order. Ties are allowed unless the pruning mode excludes them.
      let competitive = if comparator.reverse {
        if comparator.pruning == Pruning::GreaterThanOrEqualTo {
          result > 0
        } else {
          result >= 0
        }
      } else {
        if comparator.pruning == Pruning::GreaterThanOrEqualTo {
          result < 0
        } else {
          result <= 0
        }
      };

      if !competitive {
        return false;
      }
    }

    if self.leaf_top_set {
      let result = comparator
        .missing_value_as_long
        .cmp(&self.convert.value_to_long(top))
        .to_int();
      // The missing value competes at or below `top` in descending order, or at or above
      // `top` in ascending order.

      return if comparator.reverse {
        result <= 0
      } else {
        result >= 0
      };
    }
    // The missing value survived every applicable bound.
    true
  }

  pub(crate) fn set_bottom(
    &mut self,
    bottom: T::V,
    top: T::V,
    comparator: &mut NumericComparator<T::V>,
    open_doc_values: impl FnOnce(&NumericComparator<T::V>) -> Result<C>,
  ) -> Result<()> {
    comparator.queue_full = true; // A bottom slot exists once the queue is full.
    self.update_competitive_iterator(bottom, top, comparator, open_doc_values)?; // Reconsider the competitive range.
    Ok(())
  }

  pub(crate) fn copy(&mut self, doc: i32) -> Result<()> {
    self.max_doc_visited = doc;
    Ok(())
  }

  pub(super) fn set_scorer(
    &mut self,
    cost: Result<i64>,
    bottom: T::V,
    top: T::V,
    comparator: &mut NumericComparator<T::V>,
    open_doc_values: impl FnOnce(&NumericComparator<T::V>) -> Result<C>,
  ) -> Result<()> {
    // Use the scorer’s cost unless it explicitly reports an unsupported operation. In
    // that case assume every document is a candidate. Propagate other errors.
    match cost {
      Ok(c) => self.iterator_cost = c,
      Err(e) => match e.kind() {
        LuceneErrorKind::UnsupportedOperation(_) => self.iterator_cost = self.max_doc as i64,
        _ => return Err(e),
      },
    };
    self.update_competitive_iterator(bottom, top, comparator, open_doc_values)
  }

  pub(crate) fn competitive_iterator(
    &mut self,
  ) -> Option<&mut CompetitiveIterator<CompetitiveIteratorType<Box<C>>>> {
    self.competitive_iterator.as_mut()
  }

  pub(crate) fn set_hits_threshold_reached(
    &mut self,
    bottom: T::V,
    top: T::V,
    comparator: &mut NumericComparator<T::V>,
    open_doc_values: impl FnOnce(&NumericComparator<T::V>) -> Result<C>,
  ) -> Result<()> {
    comparator.hits_threshold_reached = true;
    self.update_competitive_iterator(bottom, top, comparator, open_doc_values)
  }
}
pub struct CompetitiveIterator<D> {
  competitive_iterator: D,
  doc_id: i32,
}
impl<D> CompetitiveIterator<D>
where
  D: DocIdSetIterator,
{
  pub fn new(competitive_iterator: D) -> Self {
    let doc_id = competitive_iterator.doc_id();
    Self {
      competitive_iterator,
      doc_id,
    }
  }
}
impl<D> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for CompetitiveIterator<D>
where
  D: DocIdSetIterator,
{
}
impl<D> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for CompetitiveIterator<D> where
  D: DocIdSetIterator
{
}

impl<D> DocIdSetIterator for CompetitiveIterator<D>
where
  D: DocIdSetIterator,
{
  fn doc_id(&self) -> i32 {
    self.doc_id
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.advance(self.doc_id + 1)
  }

  #[inline(always)]
  fn advance(&mut self, target: i32) -> Result<i32> {
    self.doc_id = self.competitive_iterator.advance(target)?;
    Ok(self.doc_id)
  }

  fn cost(&self) -> Result<i64> {
    self.competitive_iterator.cost()
  }
}

struct IntersectVisitorImpl<'a, T> {
  result: DocIdSetBuilder,
  max_doc_visited: i32,
  min_value_as_long: i64,
  max_value_as_long: i64,
  as_long: &'a T,
}
impl<'a, T> IntersectVisitorImpl<'a, T> {
  fn new(
    result: DocIdSetBuilder,
    max_doc_visited: i32,
    min_value_as_long: i64,
    max_value_as_long: i64,
    as_long: &'a T,
  ) -> Self {
    Self {
      result,
      max_doc_visited,
      min_value_as_long,
      max_value_as_long,
      as_long,
    }
  }
}
impl<T> IntersectVisitor for IntersectVisitorImpl<'_, T>
where
  T: ToLong,
{
  fn visit(&mut self, doc_id: i32) -> Result<()> {
    if doc_id <= self.max_doc_visited {
      return Ok(()); // Already visited or skipped
    }
    self.result.add_doc(doc_id)?;
    Ok(())
  }

  fn visit_with_packed_value(&mut self, doc_id: i32, packed_value: &[u8]) -> Result<()> {
    if doc_id <= self.max_doc_visited {
      return Ok(()); // Already visited or skipped
    }
    let l = self.as_long.bytes_to_long(packed_value);
    if l >= self.min_value_as_long && l <= self.max_value_as_long {
      self.result.add_doc(doc_id)?; // doc is competitive
    }
    Ok(())
  }

  fn compare(&self, min_packed_value: &[u8], max_packed_value: &[u8]) -> Result<Relation> {
    let min = self.as_long.bytes_to_long(min_packed_value);
    let max = self.as_long.bytes_to_long(max_packed_value);

    if min > self.max_value_as_long || max < self.min_value_as_long {
      // The cell is disjoint from the inclusive competitive range. For an ascending
      // sort, GreaterThanOrEqualTo normally sets the upper bound one below bottom.
      // GreaterThan keeps ties at bottom for later comparators to resolve.
      Ok(Relation::CellOutsideQuery)
    } else if min < self.min_value_as_long || max > self.max_value_as_long {
      Ok(Relation::CellCrossesQuery)
    } else {
      Ok(Relation::CellInsideQuery)
    }
  }

  fn grow(&mut self, count: usize) -> Result<()> {
    self.result.grow(count)?;
    Ok(())
  }
}
pub type CompetitiveIteratorType<T> =
  DocIdSetIteratorEnum3<AllDISI, T, OwnedDocIdSetBuilderIterator>;
pub trait ToLong {
  type V: PartialOrd + Copy;
  fn value_to_long(&self, v: Self::V) -> i64;
  /// Decodes sortable bytes to an `i64` using the field's point encoding.
  fn bytes_to_long(&self, bytes: &[u8]) -> i64;
}

pub enum NumericLeafComparatorDocValues<LR>
where
  LR: LeafReader,
{
  A(SortedNumericSelectorWrap<SortedNumeric<LR>>),
  B(Numeric<LR>),
}

impl<LR> DocValuesIterator for NumericLeafComparatorDocValues<LR>
where
  LR: LeafReader,
{
  #[inline(always)]
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    match self {
      Self::A(values) => values.advance_exact(target),
      Self::B(values) => values.advance_exact(target),
    }
  }
}

impl<LR> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for NumericLeafComparatorDocValues<LR>
where
  LR: LeafReader,
{
}
impl<LR> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for NumericLeafComparatorDocValues<LR>
where
  LR: LeafReader,
{
}

impl<LR> DocIdSetIterator for NumericLeafComparatorDocValues<LR>
where
  LR: LeafReader,
{
  fn doc_id(&self) -> i32 {
    match self {
      Self::A(values) => values.doc_id(),
      Self::B(values) => values.doc_id(),
    }
  }

  fn next_doc(&mut self) -> Result<i32> {
    match self {
      Self::A(values) => values.next_doc(),
      Self::B(values) => values.next_doc(),
    }
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::A(values) => values.advance(target),
      Self::B(values) => values.advance(target),
    }
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    match self {
      Self::A(values) => values.slow_advance(target),
      Self::B(values) => values.slow_advance(target),
    }
  }

  fn cost(&self) -> Result<i64> {
    match self {
      Self::A(values) => values.cost(),
      Self::B(values) => values.cost(),
    }
  }
}

impl<LR> NumericDocValues for NumericLeafComparatorDocValues<LR>
where
  LR: LeafReader,
{
  #[inline(always)]
  fn long_value(&mut self) -> Result<i64> {
    match self {
      Self::A(values) => values.long_value(),
      Self::B(values) => values.long_value(),
    }
  }
}
pub type NumericCompetitiveIterator<LR> =
  CompetitiveIterator<CompetitiveIteratorType<Box<NumericLeafComparatorDocValues<LR>>>>;
