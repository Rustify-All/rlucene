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
use crate::core::index::index_reader::Identity;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::sort_field::SortFieldType;
use crate::core::search::sorted_numeric_selector::{
  SelectedNumericDocValues, SortedNumericSelector, SortedNumericSelectorType,
  SortedNumericSelectorWrap,
};
use crate::core::search::sorted_set_selector::{
  SortedDocValuesWrap, SortedSetSelector, SortedSetSelectorType,
};
use crate::core::util::HasIdentity;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::to_parent_doc_values::{NumDV, SortedDVs, ToParentDocValues};

/// Select a value from a block of documents.
pub struct BlockJoinSelector;

/// Type of selection to perform. If none of the documents in the block have a
/// value then no value will be selected. The selection is fixed at construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockJoinSelectorType<const MIN: bool>;

impl BlockJoinSelectorType<true> {
  /// Only consider the minimum value from the block when sorting.
  pub const MIN: Self = Self;
}

impl BlockJoinSelectorType<false> {
  /// Only consider the maximum value from the block when sorting.
  pub const MAX: Self = Self;
}

impl BlockJoinSelector {
  /// Returns bits that are set if and only if any of the children of the
  /// given parent document has a value.
  pub fn wrap<'a, D: Bits + ?Sized, P: BitSet, C: BitSet>(
    docs_with_value: &'a D,
    parents: &'a P,
    children: &'a C,
  ) -> impl Bits + 'a {
    DocsWithValue {
      docs_with_value,
      parents,
      children,
      id: Identity::new(),
    }
  }
}

struct DocsWithValue<'a, D: ?Sized, P, C> {
  docs_with_value: &'a D,
  parents: &'a P,
  children: &'a C,
  id: Identity,
}

impl<D: ?Sized, P, C> HasIdentity for DocsWithValue<'_, D, P, C> {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl<D: Bits + ?Sized, P: BitSet, C: BitSet> Bits for DocsWithValue<'_, D, P, C> {
  fn get(&self, doc_id: usize) -> Result<bool> {
    debug_assert!(
      self.parents.get(doc_id)?,
      "this selector may only be used on parent documents"
    );

    if doc_id == 0 {
      // no children
      return Ok(false);
    }

    let first_potential_child = self
      .parents
      .prev_set_bit(doc_id - 1)
      .map_or(0, |prev| prev + 1);
    debug_assert!(first_potential_child <= doc_id);
    if first_potential_child == doc_id {
      // no children
      return Ok(false);
    }
    let mut child = self
      .children
      .next_set_bit_range(first_potential_child, doc_id);
    while child != NO_MORE_DOCS as usize {
      if self.docs_with_value.get(child)? {
        return Ok(true);
      }
      child = self.children.next_set_bit_range(child + 1, doc_id);
    }
    Ok(false)
  }

  fn length(&self) -> usize {
    self.docs_with_value.length()
  }
}

impl BlockJoinSelector {
  /// Selects one sorted value per parent among its children using the given selection.
  pub fn wrap_sorted_set<S: SortedSetDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool>(
    sorted_set: S,
    selection: BlockJoinSelectorType<MIN>,
    parents: P,
    children: C,
  ) -> Result<SortedDVs<SortedDocValuesWrap<S>, P, C, MIN>> {
    let values = SortedSetSelector::wrap(
      sorted_set,
      if MIN {
        SortedSetSelectorType::Min
      } else {
        SortedSetSelectorType::Max
      },
    )?;
    Self::wrap_sorted(values, selection, parents, children)
  }

  /// Selects one ordinal per parent among its children using the given selection.
  pub fn wrap_sorted<V: SortedDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool>(
    values: V,
    selection: BlockJoinSelectorType<MIN>,
    parents: P,
    children: C,
  ) -> Result<SortedDVs<V, P, C, MIN>> {
    if values.doc_id() != -1 {
      return Err(LuceneError::illegal_argument(format!(
        "values iterator was already consumed: values.docID={}",
        values.doc_id()
      )));
    }
    ToParentDocValues::wrap_sorted(values, selection, parents, children)
  }

  /// Creates an iterator for the given bit set.
  pub fn to_iter<B: BitSet>(children: B) -> Result<BitSetIterator<B>> {
    BitSetIterator::new(children, 0)
  }

  /// Selects one numeric value per parent among its children using the given selection.
  pub fn wrap_sorted_numeric<
    S: SortedNumericDocValues,
    P: BitSet,
    C: DocIdSetIterator,
    const MIN: bool,
  >(
    sorted_numerics: S,
    selection: BlockJoinSelectorType<MIN>,
    parents: P,
    children: C,
  ) -> Result<NumDV<SelectedNumericDocValues<S>, P, C, MIN>> {
    let SortedNumericSelectorWrap::Raw(values) = SortedNumericSelector::wrap(
      sorted_numerics,
      if MIN {
        SortedNumericSelectorType::Min
      } else {
        SortedNumericSelectorType::Max
      },
      SortFieldType::Long,
    )?
    else {
      return Err(LuceneError::illegal_state(
        "Expected raw numeric values for a long selector",
      ));
    };
    Self::wrap_numeric(values, selection, parents, children)
  }

  /// Iterates over child documents to select one numeric value per parent.
  pub fn wrap_numeric<V: NumericDocValues, P: BitSet, C: DocIdSetIterator, const MIN: bool>(
    values: V,
    selection: BlockJoinSelectorType<MIN>,
    parents: P,
    children: C,
  ) -> Result<NumDV<V, P, C, MIN>> {
    if values.doc_id() != -1 {
      return Err(LuceneError::illegal_argument(format!(
        "values iterator was already consumed: values.docID={}",
        values.doc_id()
      )));
    }
    ToParentDocValues::wrap_numeric(values, selection, parents, children)
  }
}
