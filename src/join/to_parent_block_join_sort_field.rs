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

use crate::core::index::doc_values::{
  DocValues, EmptyNumeric, EmptySorted, SortedNumeric, SortedSet,
};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::comparators::double_comparator::{DoubleComparator, DoubleLeafComparator};
use crate::core::search::comparators::float_comparator::{FloatComparator, FloatLeafComparator};
use crate::core::search::comparators::int_comparator::{IntComparator, IntLeafComparator};
use crate::core::search::comparators::long_comparator::{LongComparator, LongLeafComparator};
use crate::core::search::comparators::term_ord_val_comparator::{
  TermOrdValComparator, TermOrdValLeafComparator,
};
use crate::core::search::double_values_source::{DoubleBitsDecoder, FieldDoubleValues};
use crate::core::search::field_comparator::{
  FieldComparator, FieldComparatorEnum, FieldComparatorValue, TermTopValue,
};
use crate::core::search::field_doc::FieldDoc;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_field_comparator::LeafFieldComparatorEnum;
use crate::core::search::pruning::Pruning;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::{
  IndexSorterEnumSorter, MissingValueEnum, SortField, SortFieldType, SortFiledBase,
};
use crate::core::search::sorted_numeric_selector::{
  FilterNumericDocValuesImpl1, FilterNumericDocValuesImpl2, SelectedNumericDocValues,
};
use crate::core::search::sorted_set_selector::SortedDocValuesWrap;
use crate::core::store::DataOutput;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::to_parent_doc_values::{NumDV, SortedDVs};
use crate::join::{BitSetProducer, BlockJoinSelector, BlockJoinSelectorType, QueryBitSetProducer};
use std::fmt::{self, Debug, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Sorts parent documents by the lowest or highest value of a field on their children.
#[derive(Clone)]
pub struct ToParentBlockJoinSortField {
  pub(crate) base: SortField,
  // The field and its comparators share the two filters, including their query caches.
  join: Arc<BlockJoinSort>,
}

struct BlockJoinSort {
  order: bool,
  parent_filter: QueryBitSetProducer,
  child_filter: QueryBitSetProducer,
}

impl ToParentBlockJoinSortField {
  /// Orders parents by their children's values, using the sort direction to
  /// choose the lowest or highest child value.
  pub fn new<F: Into<String>>(
    field: F,
    sort_type: SortFieldType,
    reverse: bool,
    parent_filter: QueryBitSetProducer,
    child_filter: QueryBitSetProducer,
  ) -> Result<Self> {
    let base = SortField::with_reverse(Some(field), sort_type, reverse)?;
    match base.get_type() {
      SortFieldType::String
      | SortFieldType::Double
      | SortFieldType::Float
      | SortFieldType::Long
      | SortFieldType::Int => {},
      _ => {
        return Err(LuceneError::unsupported_operation(format!(
          "Sort type {sort_type} is not supported"
        )));
      },
    }
    Ok(Self {
      base,
      join: Arc::new(BlockJoinSort {
        order: reverse,
        parent_filter,
        child_filter,
      }),
    })
  }

  /// Selects the highest child value when `order` is true, independently of
  /// whether `reverse` reverses the order of the sorted parents.
  pub fn new_with_order<F: Into<String>>(
    field: F,
    sort_type: SortFieldType,
    reverse: bool,
    order: bool,
    parent_filter: QueryBitSetProducer,
    child_filter: QueryBitSetProducer,
  ) -> Result<Self> {
    let base = SortField::with_reverse(Some(field), sort_type, reverse)?;
    Ok(Self {
      base,
      join: Arc::new(BlockJoinSort {
        order,
        parent_filter,
        child_filter,
      }),
    })
  }
}

impl SortFiledBase for ToParentBlockJoinSortField {
  fn set_missing_value<T: Into<MissingValueEnum>>(&mut self, missing_value: T) -> Result<()> {
    self.base.set_missing_value(missing_value)
  }

  fn needs_scores(&self) -> bool {
    self.base.needs_scores()
  }

  type IndexSort = IndexSorterEnumSorter;

  fn get_index_sorter(&self) -> Result<Option<Self::IndexSort>> {
    self.base.get_index_sorter()
  }

  fn serialize<DO: DataOutput>(&self, out: &mut DO) -> Result<()> {
    self.base.serialize(out)
  }

  type FieldComparator = FieldComparatorEnum;

  fn get_comparator(&self, num_hits: usize, _pruning: Pruning) -> Result<Self::FieldComparator> {
    match self.base.get_type() {
      SortFieldType::String => self.get_string_comparator(num_hits),
      SortFieldType::Double => self.get_double_comparator(num_hits),
      SortFieldType::Float => self.get_float_comparator(num_hits),
      SortFieldType::Long => self.get_long_comparator(num_hits),
      SortFieldType::Int => self.get_int_comparator(num_hits),
      sort_type => Err(LuceneError::unsupported_operation(format!(
        "Sort type {sort_type} is not supported"
      ))),
    }
  }
}

impl ToParentBlockJoinSortField {
  fn get_string_comparator(&self, num_hits: usize) -> Result<FieldComparatorEnum> {
    let base = TermOrdValComparator::new(
      self.field()?,
      num_hits,
      matches!(
        self.base.get_missing_value(),
        Some(MissingValueEnum::StringLast)
      ),
      self.base.get_reverse(),
      Pruning::None,
    );
    Ok(FieldComparatorEnum::BlockJoin(BlockJoinComparator::String(
      ParentComparator {
        base,
        join: Arc::clone(&self.join),
      },
    )))
  }

  fn get_int_comparator(&self, num_hits: usize) -> Result<FieldComparatorEnum> {
    let base = IntComparator::new(
      self.field()?,
      num_hits,
      self
        .base
        .get_missing_value()
        .map(MissingValueEnum::as_i32)
        .transpose()?,
      self.base.get_reverse(),
      Pruning::None,
    );
    Ok(FieldComparatorEnum::BlockJoin(BlockJoinComparator::Int(
      ParentComparator {
        base,
        join: Arc::clone(&self.join),
      },
    )))
  }

  fn get_long_comparator(&self, num_hits: usize) -> Result<FieldComparatorEnum> {
    let base = LongComparator::new(
      self.field()?,
      num_hits,
      self
        .base
        .get_missing_value()
        .map(MissingValueEnum::as_i64)
        .transpose()?,
      self.base.get_reverse(),
      Pruning::None,
    );
    Ok(FieldComparatorEnum::BlockJoin(BlockJoinComparator::Long(
      ParentComparator {
        base,
        join: Arc::clone(&self.join),
      },
    )))
  }

  fn get_float_comparator(&self, num_hits: usize) -> Result<FieldComparatorEnum> {
    let base = FloatComparator::new(
      self.field()?,
      num_hits,
      self
        .base
        .get_missing_value()
        .map(MissingValueEnum::as_f32)
        .transpose()?,
      self.base.get_reverse(),
      Pruning::None,
    );
    Ok(FieldComparatorEnum::BlockJoin(BlockJoinComparator::Float(
      ParentComparator {
        base,
        join: Arc::clone(&self.join),
      },
    )))
  }

  fn get_double_comparator(&self, num_hits: usize) -> Result<FieldComparatorEnum> {
    let base = DoubleComparator::new(
      self.field()?,
      num_hits,
      self
        .base
        .get_missing_value()
        .map(MissingValueEnum::as_f64)
        .transpose()?,
      self.base.get_reverse(),
      Pruning::None,
    );
    Ok(FieldComparatorEnum::BlockJoin(BlockJoinComparator::Double(
      ParentComparator {
        base,
        join: Arc::clone(&self.join),
      },
    )))
  }

  fn field(&self) -> Result<&str> {
    self
      .base
      .get_field()
      .ok_or_else(|| LuceneError::illegal_state("field is required for this sort type"))
  }
}

type Bits = <QueryBitSetProducer as BitSetProducer>::BitSet;
type ParentSorted<LR, const MIN: bool> =
  SortedDVs<SortedDocValuesWrap<SortedSet<LR>>, Bits, BitSetIterator<Bits>, MIN>;
type ParentNumeric<LR, const MIN: bool> =
  NumDV<SelectedNumericDocValues<SortedNumeric<LR>>, Bits, BitSetIterator<Bits>, MIN>;

// Unpacked when opening a leaf. The comparator retains just the selected cursor.
enum ChildValues<L, H, E> {
  Min(L),
  Max(H),
  Empty(E),
}
type SortedValues<LR> = ChildValues<ParentSorted<LR, true>, ParentSorted<LR, false>, EmptySorted>;
type NumericValues<LR> =
  ChildValues<ParentNumeric<LR, true>, ParentNumeric<LR, false>, EmptyNumeric>;

impl BlockJoinSort {
  fn get_sorted_doc_values<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    context: &LeafReaderContext<IRC::LeafReader>,
    field: &str,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<SortedValues<IRC::LeafReader>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let sorted_set = DocValues::get_sorted_set(context.reader(), field)?;
    let order = self.order;
    let parents = self.parent_filter.get_bit_set(context, searcher)?;
    let children = self.child_filter.get_bit_set(context, searcher)?;
    let (Some(parents), Some(children)) = (parents, children) else {
      return Ok(ChildValues::Empty(DocValues::empty_sorted()));
    };
    let children = BlockJoinSelector::to_iter(children)?;
    if order {
      BlockJoinSelector::wrap_sorted_set(sorted_set, BlockJoinSelectorType::MAX, parents, children)
        .map(ChildValues::Max)
    } else {
      BlockJoinSelector::wrap_sorted_set(sorted_set, BlockJoinSelectorType::MIN, parents, children)
        .map(ChildValues::Min)
    }
  }

  fn get_numeric_doc_values<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    context: &LeafReaderContext<IRC::LeafReader>,
    field: &str,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<NumericValues<IRC::LeafReader>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let sorted_numeric = DocValues::get_sorted_numeric(context.reader(), field)?;
    let order = self.order;
    let parents = self.parent_filter.get_bit_set(context, searcher)?;
    let children = self.child_filter.get_bit_set(context, searcher)?;
    let (Some(parents), Some(children)) = (parents, children) else {
      return Ok(ChildValues::Empty(DocValues::empty_numeric()));
    };
    let children = BlockJoinSelector::to_iter(children)?;
    if order {
      BlockJoinSelector::wrap_sorted_numeric(
        sorted_numeric,
        BlockJoinSelectorType::MAX,
        parents,
        children,
      )
      .map(ChildValues::Max)
    } else {
      BlockJoinSelector::wrap_sorted_numeric(
        sorted_numeric,
        BlockJoinSelectorType::MIN,
        parents,
        children,
      )
      .map(ChildValues::Min)
    }
  }
}

/// A comparator that opens its values from the children of each parent.
pub enum BlockJoinComparator {
  String(ParentComparator<TermOrdValComparator>),
  Int(ParentComparator<IntComparator>),
  Long(ParentComparator<LongComparator>),
  Float(ParentComparator<FloatComparator>),
  Double(ParentComparator<DoubleComparator>),
}

pub struct ParentComparator<C> {
  pub(crate) base: C,
  join: Arc<BlockJoinSort>,
}

/// The selected child values stay concrete for the lifetime of the leaf.
pub enum BlockJoinLeafComparator<LR: LeafReader> {
  StringMin(TermOrdValLeafComparator<LR, ParentSorted<LR, true>>),
  StringMax(TermOrdValLeafComparator<LR, ParentSorted<LR, false>>),
  StringEmpty(TermOrdValLeafComparator<LR, EmptySorted>),
  IntMin(IntLeafComparator<LR, ParentNumeric<LR, true>>),
  IntMax(IntLeafComparator<LR, ParentNumeric<LR, false>>),
  IntEmpty(IntLeafComparator<LR, EmptyNumeric>),
  LongMin(LongLeafComparator<LR, ParentNumeric<LR, true>>),
  LongMax(LongLeafComparator<LR, ParentNumeric<LR, false>>),
  LongEmpty(LongLeafComparator<LR, EmptyNumeric>),
  FloatMin(FloatLeafComparator<LR, FilterNumericDocValuesImpl1<ParentNumeric<LR, true>>>),
  FloatMax(FloatLeafComparator<LR, FilterNumericDocValuesImpl1<ParentNumeric<LR, false>>>),
  FloatEmpty(FloatLeafComparator<LR, EmptyNumeric>),
  DoubleMin(
    DoubleLeafComparator<
      LR,
      FieldDoubleValues<FilterNumericDocValuesImpl2<ParentNumeric<LR, true>>, DoubleBitsDecoder>,
    >,
  ),
  DoubleMax(
    DoubleLeafComparator<
      LR,
      FieldDoubleValues<FilterNumericDocValuesImpl2<ParentNumeric<LR, false>>, DoubleBitsDecoder>,
    >,
  ),
  DoubleEmpty(DoubleLeafComparator<LR, FieldDoubleValues<EmptyNumeric, DoubleBitsDecoder>>),
}

impl BlockJoinComparator {
  pub(crate) fn get_leaf_comparator_with_searcher<IRC: IndexReaderContext, SIM: Similarity>(
    &mut self,
    context: &LeafReaderContext<IRC::LeafReader>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<BlockJoinLeafComparator<IRC::LeafReader>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    match self {
      Self::String(c) => c.get_leaf_comparator_with_searcher(context, searcher),
      Self::Int(c) => c.get_leaf_comparator_with_searcher(context, searcher),
      Self::Long(c) => c.get_leaf_comparator_with_searcher(context, searcher),
      Self::Float(c) => c.get_leaf_comparator_with_searcher(context, searcher),
      Self::Double(c) => c.get_leaf_comparator_with_searcher(context, searcher),
    }
  }

  pub(crate) fn set_top_value_from_after(
    &mut self,
    after: &Arc<FieldDoc>,
    field_index: usize,
    value: &FieldComparatorValue,
  ) -> Result<()> {
    if let Self::String(c) = self {
      value
        .as_term_val()
        .ok_or_else(|| LuceneError::illegal_state("expected term ord value comparator value"))?;
      c.base.top_value = Some(TermTopValue::After {
        doc: Arc::clone(after),
        field_index,
      });
      Ok(())
    } else {
      self.set_top_value(value.clone())
    }
  }
}

impl FieldComparator for BlockJoinComparator {
  type V = FieldComparatorValue;

  fn compare(&self, slot1: usize, slot2: usize) -> i32 {
    match self {
      Self::String(c) => c.base.compare(slot1, slot2),
      Self::Int(c) => c.base.compare(slot1, slot2),
      Self::Long(c) => c.base.compare(slot1, slot2),
      Self::Float(c) => c.base.compare(slot1, slot2),
      Self::Double(c) => c.base.compare(slot1, slot2),
    }
  }

  fn set_top_value(&mut self, value: Self::V) -> Result<()> {
    match self {
      Self::String(c) => c.base.set_top_value(
        value
          .into_term_val()
          .ok_or_else(|| LuceneError::illegal_state("expected term ord value comparator value"))?,
      ),
      Self::Int(c) => c.base.set_top_value(
        value
          .into_i32()
          .ok_or_else(|| LuceneError::illegal_state("expected int comparator value"))?,
      ),
      Self::Long(c) => c.base.set_top_value(
        value
          .into_i64()
          .ok_or_else(|| LuceneError::illegal_state("expected long comparator value"))?,
      ),
      Self::Float(c) => c.base.set_top_value(
        value
          .into_f32()
          .ok_or_else(|| LuceneError::illegal_state("expected float comparator value"))?,
      ),
      Self::Double(c) => c.base.set_top_value(
        value
          .into_f64()
          .ok_or_else(|| LuceneError::illegal_state("expected double comparator value"))?,
      ),
    }
  }

  fn value(&self, slot: usize) -> Option<Self::V> {
    match self {
      Self::String(c) => c.base.value(slot).map(FieldComparatorValue::TermVal),
      Self::Int(c) => c.base.value(slot).map(FieldComparatorValue::Int),
      Self::Long(c) => c.base.value(slot).map(FieldComparatorValue::Long),
      Self::Float(c) => c.base.value(slot).map(FieldComparatorValue::Float),
      Self::Double(c) => c.base.value(slot).map(FieldComparatorValue::Double),
    }
  }

  type LeafFieldComparator<LR: LeafReader> = LeafFieldComparatorEnum<LR>;

  fn get_leaf_comparator<LR: LeafReader>(
    &mut self,
    _context: &LeafReaderContext<LR>,
  ) -> Result<Self::LeafFieldComparator<LR>> {
    Err(LuceneError::illegal_state(
      "Block join sorting requires an IndexSearcher",
    ))
  }

  fn compare_values(&self, first: Option<&Self::V>, second: Option<&Self::V>) -> Result<i32> {
    match self {
      Self::String(c) => c.base.compare_values(
        first.and_then(FieldComparatorValue::as_term_val),
        second.and_then(FieldComparatorValue::as_term_val),
      ),
      Self::Int(c) => c.base.compare_values(
        first.and_then(FieldComparatorValue::as_i32),
        second.and_then(FieldComparatorValue::as_i32),
      ),
      Self::Long(c) => c.base.compare_values(
        first.and_then(FieldComparatorValue::as_i64),
        second.and_then(FieldComparatorValue::as_i64),
      ),
      Self::Float(c) => c.base.compare_values(
        first.and_then(FieldComparatorValue::as_f32),
        second.and_then(FieldComparatorValue::as_f32),
      ),
      Self::Double(c) => c.base.compare_values(
        first.and_then(FieldComparatorValue::as_f64),
        second.and_then(FieldComparatorValue::as_f64),
      ),
    }
  }

  fn fallback_compare(&self, first: &Self::V, second: &Self::V) -> Result<i32> {
    match self {
      Self::Double(c) => match (first.as_f64(), second.as_f64()) {
        (Some(a), Some(b)) => c.base.fallback_compare(a, b),
        _ => Err(LuceneError::illegal_state(
          "double fallback comparison received non-double values",
        )),
      },
      Self::Float(c) => match (first.as_f32(), second.as_f32()) {
        (Some(a), Some(b)) => c.base.fallback_compare(a, b),
        _ => Err(LuceneError::illegal_state(
          "float fallback comparison received non-float values",
        )),
      },
      _ => Err(LuceneError::unsupported_operation(
        "fallback comparison is not supported for this field comparator",
      )),
    }
  }

  fn set_single_sort(&mut self) {
    match self {
      Self::String(c) => c.base.set_single_sort(),
      Self::Int(c) => c.base.set_single_sort(),
      Self::Long(c) => c.base.set_single_sort(),
      Self::Float(c) => c.base.set_single_sort(),
      Self::Double(c) => c.base.set_single_sort(),
    }
  }

  fn disable_skipping(&mut self) {
    match self {
      Self::String(c) => c.base.disable_skipping(),
      Self::Int(c) => c.base.disable_skipping(),
      Self::Long(c) => c.base.disable_skipping(),
      Self::Float(c) => c.base.disable_skipping(),
      Self::Double(c) => c.base.disable_skipping(),
    }
  }
}

impl ParentComparator<TermOrdValComparator> {
  fn get_leaf_comparator_with_searcher<IRC: IndexReaderContext, SIM: Similarity>(
    &mut self,
    context: &LeafReaderContext<IRC::LeafReader>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<BlockJoinLeafComparator<IRC::LeafReader>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    use BlockJoinLeafComparator as Leaf;
    self.base.current_reader_gen += 1;
    let values = self
      .join
      .get_sorted_doc_values(context, &self.base.field, searcher)?;
    let docs_with_field = |_: &LeafReaderContext<IRC::LeafReader>, _: &str| {
      Err(LuceneError::illegal_state(
        "Block join sorting does not support pruning",
      ))
    };
    match values {
      ChildValues::Min(values) => {
        TermOrdValLeafComparator::new(context, values, docs_with_field, &mut self.base, true)
          .map(Leaf::StringMin)
      },
      ChildValues::Max(values) => {
        TermOrdValLeafComparator::new(context, values, docs_with_field, &mut self.base, true)
          .map(Leaf::StringMax)
      },
      ChildValues::Empty(values) => {
        TermOrdValLeafComparator::new(context, values, docs_with_field, &mut self.base, true)
          .map(Leaf::StringEmpty)
      },
    }
  }
}

// Each numeric leaf comparator reads the selected child values through the parent view.
// Pruning is disabled, so the leaf does not need a second cursor.
macro_rules! numeric_comparator {
  ($parent:ident, $leaf:ident::$new:ident, $min:ident, $max:ident, $empty:ident $(, $filter:ident)?) => {
    impl ParentComparator<$parent> {
      fn get_leaf_comparator_with_searcher<IRC: IndexReaderContext, SIM: Similarity>(
        &mut self,
        context: &LeafReaderContext<IRC::LeafReader>,
        searcher: &IndexSearcher<IRC, SIM>,
      ) -> Result<BlockJoinLeafComparator<IRC::LeafReader>>
      where
        IndexSearcher<IRC, SIM>: Sync,
      {
        use BlockJoinLeafComparator as Leaf;
        match self.join.get_numeric_doc_values(context, &self.base.base.field, searcher)? {
          ChildValues::Min(values) => {
            $(let values = $filter::new(values);)?
            $leaf::$new(&mut self.base, context, values, None, None).map(Leaf::$min)
          },
          ChildValues::Max(values) => {
            $(let values = $filter::new(values);)?
            $leaf::$new(&mut self.base, context, values, None, None).map(Leaf::$max)
          },
          ChildValues::Empty(values) => {
            $leaf::$new(&mut self.base, context, values, None, None).map(Leaf::$empty)
          },
        }
      }
    }
  };
}

numeric_comparator!(
  IntComparator,
  IntLeafComparator::new,
  IntMin,
  IntMax,
  IntEmpty
);
numeric_comparator!(
  LongComparator,
  LongLeafComparator::new,
  LongMin,
  LongMax,
  LongEmpty
);
// Select the minimum or maximum in sortable integer order, then convert
// the chosen float or double back to its raw bits for the leaf comparator.
numeric_comparator!(
  FloatComparator,
  FloatLeafComparator::with_doc_values,
  FloatMin,
  FloatMax,
  FloatEmpty,
  FilterNumericDocValuesImpl1
);
numeric_comparator!(
  DoubleComparator,
  DoubleLeafComparator::with_doc_values,
  DoubleMin,
  DoubleMax,
  DoubleEmpty,
  FilterNumericDocValuesImpl2
);

impl Hash for ToParentBlockJoinSortField {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.hash(state);
    self.join.child_filter.hash(state);
    (if self.join.order { 1231_i32 } else { 1237_i32 }).hash(state);
    self.join.parent_filter.hash(state);
  }
}

impl PartialEq for ToParentBlockJoinSortField {
  fn eq(&self, other: &Self) -> bool {
    std::ptr::eq(self, other)
      || (self.base == other.base
        && self.join.child_filter == other.join.child_filter
        && self.join.order == other.join.order
        && self.join.parent_filter == other.join.parent_filter)
  }
}
impl Eq for ToParentBlockJoinSortField {}

impl Display for ToParentBlockJoinSortField {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    Display::fmt(&self.base, f)
  }
}

impl Debug for ToParentBlockJoinSortField {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("ToParentBlockJoinSortField")
      .field("base", &format_args!("{}", self.base))
      .field("order", &self.join.order)
      .field("parent_filter", &self.join.parent_filter)
      .field("child_filter", &self.join.child_filter)
      .finish()
  }
}
