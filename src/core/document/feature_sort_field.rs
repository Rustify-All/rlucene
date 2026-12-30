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
use crate::core::document::feature_field::FeatureField;
use crate::core::index::BytesRef;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::{FREQS, PostingsEnum};
use crate::core::index::terms::{Terms, TermsPosting, get_terms};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::dummy::dummy_disi::DummyDISI;
use crate::core::search::field_comparator::FieldComparator;
use crate::core::search::leaf_field_comparator::LeafFieldComparator;
use crate::core::search::pruning::Pruning;
use crate::core::search::scorable::Scorable;
use crate::core::search::sort_field::{
  IndexSorterEnumSorter, MissingValueEnum, SortField, SortFieldType, SortFiledBase,
};
use crate::core::store::DataOutput;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::{CoreHelper, ToInt};
use std::fmt::{Display, Formatter};

/// Sorts by the value of a named feature in a [`FeatureField`].
#[derive(Clone, Eq, PartialEq, Hash)]
pub struct FeatureSortField {
  pub(crate) base: SortField,
  feature_name: String,
}

impl FeatureSortField {
  /// Creates a sort field for the given feature name.
  pub(crate) fn new(field: String, feature_name: String) -> Result<Self> {
    Ok(Self {
      base: SortField::with_reverse(Some(field), SortFieldType::Custom, true)?,
      feature_name,
    })
  }
}

impl SortFiledBase for FeatureSortField {
  type FieldComparator = FeatureComparator;

  fn get_comparator(&self, num_hits: usize, _pruning: Pruning) -> Result<FeatureComparator> {
    let field = self
      .base
      .get_field()
      .ok_or_else(|| LuceneError::illegal_state("field not available"))?;
    Ok(FeatureComparator::new(num_hits, field, &self.feature_name))
  }

  fn set_missing_value<T: Into<MissingValueEnum>>(&mut self, _missing_value: T) -> Result<()> {
    Err(LuceneError::illegal_argument(
      "Missing value not supported for FeatureSortField",
    ))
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
}

impl Display for FeatureSortField {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    let field = self.base.get_field().ok_or(std::fmt::Error)?;
    write!(f, "<feature:\"{field}\" featureName={}>", self.feature_name)
  }
}

/// Compares decoded `f32` values in natural order, using zero for a missing
/// feature. The sort field reverses this order to rank larger values first.
pub struct FeatureComparator {
  field: String,
  feature_name: BytesRef<Vec<u8>>,
  values: Vec<f32>,
  bottom: f32,
  top_value: f32,
}

impl FeatureComparator {
  /// Creates a comparator with one slot per hit.
  fn new(num_hits: usize, field: &str, feature_name: &str) -> Self {
    Self {
      values: vec![0.0; num_hits],
      field: field.to_owned(),
      feature_name: BytesRef::from_string(feature_name),
      bottom: 0.0,
      top_value: 0.0,
    }
  }

  fn do_set_next_reader<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
  ) -> Result<Option<TermsPosting<LR::Terms>>> {
    let terms = get_terms(context.reader(), &self.field)?;
    let mut terms_enum = terms.iterator()?;
    if terms_enum.seek_exact(&self.feature_name)? {
      Ok(Some(
        terms_enum.postings_with_flags(None, i32::from(FREQS))?,
      ))
    } else {
      Ok(None)
    }
  }
}

// The postings type depends on the leaf reader. Slots, bottom and top value
// stay on FeatureComparator across leaves.
pub struct FeatureLeafComparator<P> {
  current_reader_postings_values: Option<P>,
}

impl<P: PostingsEnum> FeatureLeafComparator<P> {
  fn get_value_for_doc(&mut self, doc: i32) -> Result<f32> {
    let Some(postings) = &mut self.current_reader_postings_values else {
      return Ok(0.0);
    };
    let current = postings.doc_id();
    if doc >= current && (current == doc || postings.advance(doc)? == doc) {
      Ok(FeatureField::decode_feature_value(postings.freq()? as f32))
    } else {
      Ok(0.0)
    }
  }
}

impl FieldComparator for FeatureComparator {
  type V = f32;
  type LeafFieldComparator<LR: LeafReader> = FeatureLeafComparator<TermsPosting<LR::Terms>>;

  fn get_leaf_comparator<LR: LeafReader>(
    &mut self,
    context: &LeafReaderContext<LR>,
  ) -> Result<Self::LeafFieldComparator<LR>> {
    Ok(FeatureLeafComparator {
      current_reader_postings_values: self.do_set_next_reader(context)?,
    })
  }

  fn compare(&self, slot1: usize, slot2: usize) -> i32 {
    CoreHelper::compare_f32(self.values[slot1], self.values[slot2]).to_int()
  }

  fn set_top_value(&mut self, value: f32) -> Result<()> {
    self.top_value = value;
    Ok(())
  }

  fn value(&self, slot: usize) -> Option<f32> {
    Some(self.values[slot])
  }

  fn compare_values(&self, first: Option<&f32>, second: Option<&f32>) -> Result<i32> {
    Ok(match (first, second) {
      (None, None) => 0,
      (None, Some(_)) => -1,
      (Some(_), None) => 1,
      (Some(first), Some(second)) => CoreHelper::compare_f32(*first, *second).to_int(),
    })
  }
}

impl<P: PostingsEnum> LeafFieldComparator for FeatureLeafComparator<P> {
  type FieldComparator = FeatureComparator;

  fn compare_bottom<S: Scorable + ?Sized>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut FeatureComparator,
  ) -> Result<i32> {
    Ok(CoreHelper::compare_f32(comparator.bottom, self.get_value_for_doc(doc)?).to_int())
  }

  fn copy<S: Scorable + ?Sized>(
    &mut self,
    slot: usize,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut FeatureComparator,
  ) -> Result<()> {
    comparator.values[slot] = self.get_value_for_doc(doc)?;
    Ok(())
  }

  fn set_bottom(&mut self, slot: usize, comparator: &mut FeatureComparator) -> Result<()> {
    comparator.bottom = comparator.values[slot];
    Ok(())
  }

  fn compare_top<S: Scorable + ?Sized>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    comparator: &mut FeatureComparator,
  ) -> Result<i32> {
    Ok(CoreHelper::compare_f32(comparator.top_value, self.get_value_for_doc(doc)?).to_int())
  }

  fn set_scorer<S: Scorable + ?Sized>(
    &mut self,
    _scorer: &mut S,
    _comparator: &mut FeatureComparator,
  ) -> Result<()> {
    Ok(())
  }

  type DocIdSetIteratorRef<'a>
    = DummyDISI
  where
    Self: 'a;
}
