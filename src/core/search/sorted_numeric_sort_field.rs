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
use crate::core::index::index_sorter::ComparableProvidersVisitor;

use crate::core::index::doc_values::{
  DocValues, NumericDocValuesEnum3WithEmpty, SortedNumeric, SortedNumericDocValuesEnum3WithEmpty,
};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_sorter::{
  CPEnumType2, ComparableProviderEnum4, DocComparatorImpl, DoubleSorter, FloatSorter, IndexSorter,
  IntSorter, LongSorter, NumericDocValuesProvider,
};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::ordinal_map::OrdinalMap;
use crate::core::index::sort_field_provider::SortFieldProvider;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::search::comparators::double_comparator::{DoubleComparator, DoubleLeafComparator};
use crate::core::search::comparators::float_comparator::{FloatComparator, FloatLeafComparator};
use crate::core::search::comparators::int_comparator::{IntComparator, IntLeafComparator};
use crate::core::search::comparators::long_comparator::{LongComparator, LongLeafComparator};
use crate::core::search::comparators::numeric_comparator::{
  NumericLeafComparatorDocValues, prepare_numeric_doc_values,
};
use crate::core::search::field_comparator::{FieldComparator, FieldComparatorEnum};
use crate::core::search::leaf_field_comparator::LeafFieldComparatorEnum;
use crate::core::search::pruning::Pruning;
use crate::core::search::sort_field::{MissingValueEnum, SortField, SortFieldType, SortFiledBase};
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::search::sorted_numeric_selector::{
  MaxValue, MinValue, SelectedNumericDocValues, SortedNumericSelector, SortedNumericSelectorType,
  SortedNumericSelectorWrap,
};
use crate::core::store::{DataInput, DataOutput};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::numeric_utils::NumericUtils;
use std::fmt::Display;
use std::hash::{Hash, Hasher};

/// SortField for [`SortedNumericDocValues`].
///
/// A SortedNumericDocValues contains multiple values for a field, so sorting with this technique
/// "selects" a value as the representative sort value for the document.
///
/// By default, the minimum value in the list is selected as the sort value, but this can be
/// customized.
///
/// Like sorting by string, this also supports sorting missing values as first or last, via
/// [`SortFiledBase::set_missing_value`].
///
/// See also: [`SortedNumericSelector`]
#[derive(Clone)]
pub struct SortedNumericSortField {
  /// Selects the representative value of a document with multiple values.
  selector: SortedNumericSelectorType,
  pub(crate) base: SortField,
  pub(crate) type_: SortFieldType,
}
impl SortedNumericSortField {
  /// Creates a sort by the minimum value in the set for the document.
  ///
  /// # Arguments
  ///
  /// * `field` - Name of the field to sort by. Must not be empty.
  /// * `sort_field_type` - Type of values.
  pub fn new<T>(field: T, sort_field_type: SortFieldType) -> Result<Self>
  where
    T: Into<String>,
  {
    Self::with_reverse(field, sort_field_type, false)
  }

  /// Creates a sort, possibly in reverse, by the minimum value in the set for
  /// the document.
  ///
  /// # Arguments
  ///
  /// * `field` - Name of the field to sort by. Must not be empty.
  /// * `sort_field_type` - Type of values.
  /// * `reverse` - `true` if natural order should be reversed.
  pub fn with_reverse<T>(field: T, sort_field_type: SortFieldType, reverse: bool) -> Result<Self>
  where
    T: Into<String>,
  {
    Self::with_selector(
      field,
      sort_field_type,
      reverse,
      SortedNumericSelectorType::Min,
    )
  }
  /// Creates a sort, possibly in reverse, specifying how the sort value from
  /// the document's set is selected.
  ///
  /// # Arguments
  ///
  /// * `field` - Name of the field to sort by.
  /// * `sort_field_type` - Type of values.
  /// * `reverse` - `true` if natural order should be reversed.
  /// * `selector` - Custom selector type for choosing the sort value from the
  ///   set.
  pub fn with_selector<T>(
    field: T,
    sort_field_type: SortFieldType,
    reverse: bool,
    selector: SortedNumericSelectorType,
  ) -> Result<Self>
  where
    T: Into<String>,
  {
    let sort_field = SortField::with_reverse(Some(field), SortFieldType::Custom, reverse)?;
    Ok(SortedNumericSortField {
      selector,
      base: sort_field,
      type_: sort_field_type,
    })
  }
  pub fn read_selector_type<DI>(data_input: &mut DI) -> Result<SortedNumericSelectorType>
  where
    DI: DataInput,
  {
    let selector_type = data_input.read_int()?;

    match selector_type {
      0 => Ok(SortedNumericSelectorType::Min),
      1 => Ok(SortedNumericSelectorType::Max),
      _ => Err(LuceneError::illegal_argument(format!(
        "Cannot deserialize SortedNumericSortField - unknown selector type: {selector_type}"
      ))),
    }
  }

  /// Returns the numeric type used by this sort.
  pub fn get_numeric_type(&self) -> SortFieldType {
    self.type_
  }
}

impl SortFiledBase for SortedNumericSortField {
  fn set_missing_value<T>(&mut self, missing_value: T) -> Result<()>
  where
    T: Into<MissingValueEnum>,
  {
    self.base.missing_value = Some(missing_value.into());
    Ok(())
  }

  fn needs_scores(&self) -> bool {
    self.base.needs_scores()
  }

  type IndexSort = IndexSorterNumeric;

  fn get_index_sorter(&self) -> Result<Option<Self::IndexSort>> {
    debug_assert!(self.base.get_field().is_some());
    let get_value = NPImpl2::new(
      self.selector,
      self.type_,
      self
        .base
        .get_field()
        .ok_or_else(|| LuceneError::illegal_state("field not available"))?
        .to_string(),
    );
    match self.type_ {
      SortFieldType::Int => Ok(Some(IndexSorterNumeric::Int(IntSorter::new(
        NumericProvider::NAME,
        self.base.missing_value.clone(),
        self.base.reverse,
        get_value,
      )?))),
      SortFieldType::Long => Ok(Some(IndexSorterNumeric::Long(LongSorter::new(
        NumericProvider::NAME,
        self.base.missing_value.clone(),
        self.base.reverse,
        get_value,
      )?))),
      SortFieldType::Double => Ok(Some(IndexSorterNumeric::Double(DoubleSorter::new(
        NumericProvider::NAME,
        self.base.missing_value.clone(),
        self.base.reverse,
        get_value,
      )?))),
      SortFieldType::Float => Ok(Some(IndexSorterNumeric::Float(FloatSorter::new(
        NumericProvider::NAME,
        self.base.missing_value.clone(),
        self.base.reverse,
        get_value,
      )?))),
      _ => Ok(None),
    }
  }

  fn serialize<DO>(&self, out: &mut DO) -> Result<()>
  where
    DO: DataOutput,
  {
    debug_assert!(self.base.get_field().is_some());
    out.write_string(
      self
        .base
        .get_field()
        .ok_or_else(|| LuceneError::illegal_state("field not available"))?,
    )?;
    out.write_string(self.type_.as_ref())?;
    out.write_int(if self.base.reverse { 1 } else { 0 })?;
    out.write_int(self.selector as i32)?;
    if let Some(missing_value) = &self.base.missing_value {
      out.write_int(1)?;
      match self.type_ {
        SortFieldType::Int => {
          if let MissingValueEnum::Int(value) = missing_value {
            out.write_int(*value)?;
          } else {
            return Err(LuceneError::illegal_state(
              "Missing value type mismatch for INT.".to_string(),
            ));
          }
        },
        SortFieldType::Long => {
          if let MissingValueEnum::Long(value) = missing_value {
            out.write_long(*value)?;
          } else {
            return Err(LuceneError::illegal_state(
              "Missing value type mismatch for LONG.".to_string(),
            ));
          }
        },
        SortFieldType::Float => {
          if let MissingValueEnum::Float(value) = missing_value {
            out.write_int(NumericUtils::float_to_sortable_int(*value))?;
          } else {
            return Err(LuceneError::illegal_state(
              "Missing value type mismatch for FLOAT.".to_string(),
            ));
          }
        },
        SortFieldType::Double => {
          if let MissingValueEnum::Double(value) = missing_value {
            out.write_long(NumericUtils::double_to_sortable_long(*value))?;
          } else {
            return Err(LuceneError::illegal_state(
              "Missing value type mismatch for DOUBLE.".to_string(),
            ));
          }
        },
        SortFieldType::Custom
        | SortFieldType::Doc
        | SortFieldType::Rewritable
        | SortFieldType::StringVal
        | SortFieldType::Score
        | SortFieldType::String => {
          return Err(LuceneError::illegal_state(format!(
            "Cannot serialize field of type {:?}.",
            self.type_
          )));
        },
      }
    } else {
      out.write_int(0)?;
    }

    Ok(())
  }

  type FieldComparator = FieldComparatorEnum;

  fn get_comparator(&self, num_hits: usize, pruning: Pruning) -> Result<Self::FieldComparator> {
    // we can use sort optimization with points if selector is MIN or MAX,
    // because we can still build successful iterator over points in this case.
    let is_min_or_max = matches!(
      self.selector,
      SortedNumericSelectorType::Max | SortedNumericSelectorType::Min
    );
    let pruning = if is_min_or_max {
      pruning
    } else {
      Pruning::None
    };
    let field = self
      .base
      .get_field()
      .ok_or_else(|| LuceneError::illegal_state("field not available"))?
      .to_string();
    let reverse = self.base.reverse;
    let mut field_comparator: FieldComparatorEnum = match self.type_ {
      SortFieldType::Int => {
        let missing = match self.base.missing_value.as_ref() {
          Some(value) => Some(value.as_i32()?),
          None => None,
        };
        let base = IntComparator::new(field, num_hits, missing, reverse, pruning);
        SortedNumericIntComparator::new(base, self.selector, self.type_).into()
      },

      SortFieldType::Float => {
        let missing = match self.base.missing_value.as_ref() {
          Some(value) => Some(value.as_f32()?),
          None => None,
        };
        let base = FloatComparator::new(field, num_hits, missing, reverse, pruning);
        SortedNumericFloatComparator::new(base, self.selector, self.type_).into()
      },

      SortFieldType::Long => {
        let missing = match self.base.missing_value.as_ref() {
          Some(value) => Some(value.as_i64()?),
          None => None,
        };
        let base = LongComparator::new(field, num_hits, missing, reverse, pruning);
        SortedNumericLongComparator::new(base, self.selector, self.type_).into()
      },

      SortFieldType::Double => {
        let missing = match self.base.missing_value.as_ref() {
          Some(value) => Some(value.as_f64()?),
          None => None,
        };
        let base = DoubleComparator::new(field, num_hits, missing, reverse, pruning);
        SortedNumericDoubleComparator::new(base, self.selector, self.type_).into()
      },
      _ => {
        return Err(LuceneError::illegal_state(format!(
          "Cannot create comparator for type {:?}",
          self.type_
        )));
      },
    };
    #[allow(deprecated)]
    if !self.base.optimize_sort_with_indexed_data {
      field_comparator.disable_skipping()
    }
    Ok(field_comparator)
  }
}
impl Display for SortedNumericSortField {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    let field = match self.base.get_field() {
      Some(f) => f,
      None => return Err(std::fmt::Error),
    };
    debug_assert!(self.base.get_field().is_some());
    let reverse = if self.base.reverse { "!" } else { "" };
    let buffer = if let Some(missing_value) = &self.base.missing_value {
      format!(
        "<sortednumeric: \"{field}\">{reverse} missingValue={missing_value} selector={:?} type={:?}",
        self.selector, self.type_
      )
    } else {
      format!(
        "<sortednumeric: \"{field}\">{reverse} selector={:?} type={:?}",
        self.selector, self.type_
      )
    };
    write!(f, "{buffer}")
  }
}
impl Hash for SortedNumericSortField {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.type_.hash(state);
    self.selector.hash(state);
    self.base.hash(state);
  }
}

/// Reads and writes the sort configuration for [`SortedNumericSortField`].
pub struct NumericProvider;
impl NumericProvider {
  /// The name this Provider is registered under.
  pub const NAME: &'static str = "SortedNumericSortField";
}
impl SortFieldProvider for NumericProvider {
  fn read_sort_field<DI>(&self, data_input: &mut DI) -> Result<SortFieldEnum>
  where
    DI: DataInput,
  {
    let field_name = data_input.read_string()?.into_owned();
    let field_type = SortFieldType::read_type(data_input)?;
    let reverse = data_input.read_int()? == 1;
    let selector = SortedNumericSortField::read_selector_type(data_input)?;
    let mut sorted_numeric_sort_field =
      SortedNumericSortField::with_selector(field_name, field_type, reverse, selector)?;
    let value = data_input.read_int()?;
    if value == 1 {
      match field_type {
        SortFieldType::Int => {
          let missing_value = data_input.read_int()?;
          sorted_numeric_sort_field.set_missing_value(missing_value)?;
        },
        SortFieldType::Long => {
          let missing_value = data_input.read_long()?;
          sorted_numeric_sort_field.set_missing_value(missing_value)?;
        },
        SortFieldType::Float => {
          let missing_value = NumericUtils::sortable_int_to_float(data_input.read_int()?);
          sorted_numeric_sort_field.set_missing_value(missing_value)?;
        },
        SortFieldType::Double => {
          let missing_value = NumericUtils::sortable_long_to_double(data_input.read_long()?);
          sorted_numeric_sort_field.set_missing_value(missing_value)?;
        },
        SortFieldType::Custom
        | SortFieldType::Doc
        | SortFieldType::Rewritable
        | SortFieldType::StringVal
        | SortFieldType::Score
        | SortFieldType::String => {
          return Err(LuceneError::illegal_state(format!(
            "Cannot deserialize sort of type {field_type:?}"
          )));
        },
      }
    } else {
      debug_assert!(value == 0);
    }
    Ok(sorted_numeric_sort_field.into())
  }

  fn write_sort_field<DO>(&self, sf: &SortFieldEnum, output: &mut DO) -> Result<()>
  where
    DO: DataOutput,
  {
    sf.serialize(output)
  }
}
impl PartialEq for SortedNumericSortField {
  fn eq(&self, other: &Self) -> bool {
    if self.base != other.base {
      return false;
    }
    self.selector == other.selector && self.type_ == other.type_
  }
}
impl Eq for SortedNumericSortField {}

pub struct NPImpl2 {
  selector: SortedNumericSelectorType,
  sort_field_type: SortFieldType,
  field: String,
}
impl NPImpl2 {
  pub fn new<FName>(
    selector: SortedNumericSelectorType,
    sort_field_type: SortFieldType,
    field: FName,
  ) -> Self
  where
    FName: Into<String>,
  {
    let field = field.into();
    Self {
      selector,
      sort_field_type,
      field,
    }
  }
}
pub type NPImpl1Type<LR> = SortedNumericSelectorWrap<SortedNumeric<LR>>;
impl NumericDocValuesProvider for NPImpl2 {
  type NumericDocValues<LR>
    = NPImpl1Type<LR>
  where
    LR: LeafReader;

  fn get<LR>(&self, leaf_reader: &LR) -> Result<Self::NumericDocValues<LR>>
  where
    LR: LeafReader,
  {
    SortedNumericSelector::wrap(
      DocValues::get_sorted_numeric(leaf_reader, &self.field)?,
      self.selector,
      self.sort_field_type,
    )
  }
}

pub enum IndexSorterNumeric {
  Int(IntSorter<NPImpl2>),
  Long(LongSorter<NPImpl2>),
  Double(DoubleSorter<NPImpl2>),
  Float(FloatSorter<NPImpl2>),
}
impl IndexSorter for IndexSorterNumeric {
  fn get_provider_name(&self) -> &str {
    match self {
      IndexSorterNumeric::Int(i) => i.get_provider_name(),
      IndexSorterNumeric::Long(l) => l.get_provider_name(),
      IndexSorterNumeric::Double(d) => d.get_provider_name(),
      IndexSorterNumeric::Float(f) => f.get_provider_name(),
    }
  }

  type ComparableProvider<LR>
    = CPEnumType2<NPImpl2, LR>
  where
    LR: LeafReader;

  fn visit_comparable_providers<LR, V>(&self, readers: &[LR], visitor: V) -> Result<V::Output>
  where
    LR: LeafReader,
    V: ComparableProvidersVisitor,
  {
    match self {
      Self::Int(sorter) => sorter.visit_comparable_providers(readers, visitor),
      Self::Long(sorter) => sorter.visit_comparable_providers(readers, visitor),
      Self::Double(sorter) => sorter.visit_comparable_providers(readers, visitor),
      Self::Float(sorter) => sorter.visit_comparable_providers(readers, visitor),
    }
  }

  fn get_comparable_providers_per_reader<LR>(
    &self,
    reader: &LR,
    reader_index: usize,
    formated_missing_value: &MissingValueEnum,
    _ordinal_map: Option<&OrdinalMap>,
  ) -> Result<Self::ComparableProvider<LR>>
  where
    LR: LeafReader,
  {
    match self {
      IndexSorterNumeric::Int(i) => Ok(ComparableProviderEnum4::Int(
        i.get_comparable_providers_per_reader(reader, reader_index, formated_missing_value, None)?,
      )),
      IndexSorterNumeric::Long(l) => Ok(ComparableProviderEnum4::Long(
        l.get_comparable_providers_per_reader(reader, reader_index, formated_missing_value, None)?,
      )),
      IndexSorterNumeric::Double(d) => Ok(ComparableProviderEnum4::Double(
        d.get_comparable_providers_per_reader(reader, reader_index, formated_missing_value, None)?,
      )),
      IndexSorterNumeric::Float(f) => Ok(ComparableProviderEnum4::Float(
        f.get_comparable_providers_per_reader(reader, reader_index, formated_missing_value, None)?,
      )),
    }
  }

  fn get_missing_value(&self) -> MissingValueEnum {
    match self {
      IndexSorterNumeric::Int(i) => i.get_missing_value(),
      IndexSorterNumeric::Long(l) => l.get_missing_value(),
      IndexSorterNumeric::Double(d) => d.get_missing_value(),
      IndexSorterNumeric::Float(f) => f.get_missing_value(),
    }
  }

  type DocComparator = DocComparatorImpl;

  fn get_doc_comparator<LR>(&self, leaf_reader: &LR, max_doc: i32) -> Result<Self::DocComparator>
  where
    LR: LeafReader,
  {
    match self {
      IndexSorterNumeric::Int(i) => Ok(DocComparatorImpl::Int(
        i.get_doc_comparator(leaf_reader, max_doc)?,
      )),
      IndexSorterNumeric::Long(l) => Ok(DocComparatorImpl::Long(
        l.get_doc_comparator(leaf_reader, max_doc)?,
      )),
      IndexSorterNumeric::Double(d) => Ok(DocComparatorImpl::Double(
        d.get_doc_comparator(leaf_reader, max_doc)?,
      )),
      IndexSorterNumeric::Float(f) => Ok(DocComparatorImpl::Float(
        f.get_doc_comparator(leaf_reader, max_doc)?,
      )),
    }
  }
}
macro_rules! impl_sorted_numeric_comparator {
  ($name:ident, $base:ty, $leaf:ident) => {
    impl_sorted_numeric_comparator!(
      @leaf $name, $base, LR, <$base as FieldComparator>::LeafFieldComparator<LR>,
      |parent, context| { $leaf::new(&mut parent.base, context, None, None) }
    );
  };
  (@integral $name:ident, $base:ty, $leaf:ident,
    $other:ident, $single:ident, $numeric:ident, $empty:ident, $min:ident, $max:ident
  ) => {
    impl_sorted_numeric_comparator!(
      @leaf $name, $base, LR, LeafFieldComparatorEnum<LR>, |parent, context| {
        let Some((selector, SortFieldType::Int | SortFieldType::Long)) = parent.base.base.selector else {
          let (values, candidate, context_reader) =
            prepare_numeric_doc_values!(parent.base.base, context, None, None);
          return $leaf::new(&mut parent.base, context, values, candidate, context_reader)
            .map(LeafFieldComparatorEnum::$other);
        };
        let mut values = DocValues::get_sorted_numeric(context.reader(), &parent.base.base.field)?;
        macro_rules! selected {
          ($values:expr, $kind:ident) => {{
            let selected_values = $values;
            let context_reader = context.clone_reader();
            let candidate = if context_reader.is_none() {
              Some(parent.base.base.get_numeric_doc_values(Some(context.reader()))?)
            } else {
              None
            };
            $leaf::new(&mut parent.base, context, selected_values, candidate, context_reader)
              .map(LeafFieldComparatorEnum::$kind)
          }};
        }

        // Integral selectors keep the original numeric value, so the leaf can
        // consume the selected cursor without building the floating-point wrapper.
        if values.is_single_valued() {
          let single = DocValues::unwrap_singleton_numeric(&mut values)?;
          drop(values);
          return match single {
            NumericDocValuesEnum3WithEmpty::A(values) => selected!(values, $single),
            NumericDocValuesEnum3WithEmpty::B(values) => selected!(values, $numeric),
            NumericDocValuesEnum3WithEmpty::C(values) => selected!(values, $empty),
          };
        }

        match (selector, values) {
          (SortedNumericSelectorType::Min, SortedNumericDocValuesEnum3WithEmpty::A(values)) =>
            selected!(MinValue::new(values), $min),
          (SortedNumericSelectorType::Max, SortedNumericDocValuesEnum3WithEmpty::A(values)) =>
            selected!(MaxValue::new(values), $max),
          (selector, values) => {
            let view = match selector {
              SortedNumericSelectorType::Min => SelectedNumericDocValues::Min(MinValue::new(values)),
              SortedNumericSelectorType::Max => SelectedNumericDocValues::Max(MaxValue::new(values)),
            };
            selected!(NumericLeafComparatorDocValues::A(SortedNumericSelectorWrap::Raw(view)), $other)
          },
        }
      }
    );
  };
  (@leaf $name:ident, $base:ty, $reader:ident, $output:ty, |$parent:ident, $context:ident| $body:block) => {
    pub struct $name {
      pub(crate) base: $base,
    }

    impl $name {
      pub fn new(
        mut base: $base,
        selector: SortedNumericSelectorType,
        type_: SortFieldType,
      ) -> Self {
        base.base.selector = Some((selector, type_));
        Self { base }
      }
    }

    impl FieldComparator for $name {
      type V = <$base as FieldComparator>::V;

      #[inline]
      fn compare(&self, slot1: usize, slot2: usize) -> i32 {
        self.base.compare(slot1, slot2)
      }

      fn set_top_value(&mut self, value: Self::V) -> Result<()> {
        self.base.set_top_value(value)
      }

      fn value(&self, slot: usize) -> Option<Self::V> {
        self.base.value(slot)
      }

      type LeafFieldComparator<$reader>
        = $output
      where
        $reader: LeafReader;

      fn get_leaf_comparator<$reader>(
        &mut self,
        $context: &LeafReaderContext<$reader>,
      ) -> Result<Self::LeafFieldComparator<$reader>>
      where
        $reader: LeafReader,
      {
        let $parent = self;
        $body
      }

      fn compare_values(&self, first: Option<&Self::V>, second: Option<&Self::V>) -> Result<i32> {
        self.base.compare_values(first, second)
      }

      fn fallback_compare(&self, first: &Self::V, second: &Self::V) -> Result<i32> {
        self.base.fallback_compare(first, second)
      }

      fn set_single_sort(&mut self) {
        self.base.set_single_sort();
      }

      fn disable_skipping(&mut self) {
        self.base.disable_skipping();
      }
    }
  };
}

impl_sorted_numeric_comparator!(
  @integral SortedNumericIntComparator, IntComparator, IntLeafComparator,
  Int, IntSelectedSingleton, IntSelectedNumeric, IntSelectedEmpty, IntSelectedMin, IntSelectedMax
);
impl_sorted_numeric_comparator!(
  @integral SortedNumericLongComparator, LongComparator, LongLeafComparator,
  Long, LongSelectedSingleton, LongSelectedNumeric, LongSelectedEmpty, LongSelectedMin, LongSelectedMax
);
impl_sorted_numeric_comparator!(
  SortedNumericFloatComparator,
  FloatComparator,
  FloatLeafComparator
);
impl_sorted_numeric_comparator!(
  SortedNumericDoubleComparator,
  DoubleComparator,
  DoubleLeafComparator
);
