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
use crate::core::document::feature_double_values_source::FeatureDoubleValues;
use crate::core::document::feature_sort_field::FeatureLeafComparator;
use crate::core::document::lat_lon_point_distance_comparator::LatLonPointDistanceLeafComparator;
use crate::core::document::xy_point_distance_comparator::XYPointDistanceLeafComparator;
use crate::core::index::doc_values::{
  Binary, EmptyNumeric, EmptySorted, Sorted, SortedNumeric, SortedNumericDocValuesEnum3WithEmpty,
  SortedSet,
};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::singleton_sorted_numeric_doc_values::SingletonSortedNumericDocValues;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::terms::TermsPosting;
use crate::core::search::comparators::doc_comparator::{DocComparatorIterator, DocLeafComparator};
use crate::core::search::comparators::double_comparator::DoubleLeafComparator;
use crate::core::search::comparators::float_comparator::FloatLeafComparator;
use crate::core::search::comparators::int_comparator::IntLeafComparator;
use crate::core::search::comparators::long_comparator::LongLeafComparator;
use crate::core::search::comparators::numeric_comparator::NumericCompetitiveIterator;
use crate::core::search::comparators::term_ord_val_comparator::{
  TermOrdValCompetitiveIterator, TermOrdValLeafComparator,
};
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, DocIdSetIteratorEnum3};
use crate::core::search::double_values::{DoubleValues, EmptyDoubleValues};
use crate::core::search::double_values_source::{
  ConstantDoubleValues, DoubleBitsDecoder, DoubleValuesHolder, FieldDoubleValues, FloatBitsDecoder,
  LongDoubleValues, LongToDoubleDecoder, LongToDoubleFunction, ScoresDoubleValues,
  SortableLongDoubleValues,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::field_comparator::{
  FieldComparator, FieldComparatorEnum, RelevanceLeafComparator, TermValLeafComparator,
};
use crate::core::search::long_values_source::ConstantLongValues;
use crate::core::search::scorable::Scorable;
use crate::core::search::sorted_numeric_selector::{
  FilterNumericDocValuesImpl1, FilterNumericDocValuesImpl2, MaxValue as NumericMax,
  MinValue as NumericMin,
};
use crate::core::search::sorted_set_selector::{
  MaxValue, MiddleMaxValue, MiddleMinValue, MinValue,
};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::to_parent_block_join_sort_field::{BlockJoinComparator, BlockJoinLeafComparator};
use crate::queries::function::function_values::LeafFunctionValues;
use crate::queries::function::index_reader_functions::TermFreqDoubleValues;
use crate::queries::function::value_source::ValueSourceLeafComparator;
use crate::spatial3d::geo_3d_point_distance_comparator::Geo3DPointDistanceLeafComparator;
use crate::spatial3d::geo_3d_point_outside_distance_comparator::Geo3DPointOutsideDistanceLeafComparator;
use crate::spatial3d::geom;
use crate::spatial3d::geom::standard_objects::{GeoDistanceSortShape, GeoOutsideDistanceSortShape};
use std::sync::Arc;

/// Expert: comparator that gets instantiated on each leaf from a top-level
/// [`FieldComparator`]
/// instance.
///
/// A leaf comparator must define these functions:
///
/// - [`set_bottom`](LeafFieldComparator::set_bottom) This method is called by
///   [`FieldValueHitQueue`](crate::core::search::field_value_hit_queue::FieldValueHitQueue)
///   to notify the [`FieldComparator`] of the current weakest ("bottom") slot.
///   Note that this slot may not hold the weakest value according to your
///   comparator, in cases where your comparator is not the primary one (i.e.,
///   is only used to break ties from the comparators before it).
/// - [`compare_bottom`](LeafFieldComparator::compare_bottom) Compare a new hit
///   (document ID) against the "weakest" (bottom) entry in the queue.
/// - [`compare_top`](LeafFieldComparator::compare_top) Compares a new hit
///   (document ID) against the top value previously set by a call to
///   [`FieldComparator::set_top_value`].
/// - [`copy`](LeafFieldComparator::copy) Installs a new hit into the priority
///   queue. The
///   [`FieldValueHitQueue`](crate::core::search::field_value_hit_queue::FieldValueHitQueue)
///   calls this method when a new hit is competitive.
///
/// # See Also
/// - [`FieldComparator`]
///
/// # Lucene Experimental
/// This API is experimental and may change in future versions.
pub trait LeafFieldComparator {
  type FieldComparator: FieldComparator;
  /// Set the bottom slot, i.e., the "weakest" (sorted last) entry in the
  /// queue. When `compare_bottom` is called, you should compare against
  /// this slot.
  ///
  /// This will always be called before `compare_bottom`.
  ///
  /// # Arguments
  /// - `slot`: The currently weakest (sorted last) slot in the queue.
  ///
  /// # Errors
  /// Returns an error if an I/O error occurs.
  fn set_bottom(&mut self, slot: usize, comparator: &mut Self::FieldComparator) -> Result<()>;

  /// Compare the bottom of the queue with this document.
  ///
  /// This will only be invoked after `set_bottom` has been called. This
  /// should return the same result as if `bottom` were slot1 and the new
  /// document were slot2.
  ///
  /// For a search that hits many results, this method will be the hotspot
  /// (invoked the most frequently).
  ///
  /// # Arguments
  /// - `doc`: The document ID that was hit.
  /// - `scorer`: The scorer instance currently used to evaluate the hit.
  /// - `comparator`: The parent field comparator associated with this leaf comparator.
  ///
  /// # Returns
  /// - `N < 0` if the doc's value is sorted after the bottom entry (not
  ///   competitive).
  /// - `N > 0` if the doc's value is sorted before the bottom entry.
  /// - `0` if they are equal.
  ///
  /// # Errors
  /// Returns an error if an I/O error occurs.
  fn compare_bottom<S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized;

  /// Compare the top value with this document.
  ///
  /// This will only be invoked after `set_top_value` has been called. This
  /// should return the same result as if `top_value` were slot1 and the
  /// new document were slot2.
  ///
  /// Only called when paging through results with `IndexSearcher::search_after`.
  /// # Arguments
  /// - `doc`: The document ID that was hit.
  /// - `scorer`: The scorer instance currently used to evaluate the hit.
  /// - `comparator`: The parent field comparator associated with this leaf comparator.
  ///
  /// # Returns
  /// - `N < 0` if the doc's value is sorted after the top entry (not
  ///   competitive).
  /// - `N > 0` if the doc's value is sorted before the top entry.
  /// - `0` if they are equal.
  ///
  /// # Errors
  /// Returns an error if an I/O error occurs.
  fn compare_top<S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized;

  /// Called when a new hit is competitive.
  ///
  /// You should copy any state associated with this document that will be
  /// required for future comparisons into the specified slot.
  ///
  /// # Arguments
  /// - `slot`: The slot to copy the hit to.
  /// - `doc`: The document ID relative to the current reader.
  /// - `scorer`: The scorer instance currently used to evaluate the hit.
  /// - `comparator`: The parent field comparator associated with this leaf comparator.
  ///
  /// # Errors
  /// Returns an error if an I/O error occurs.
  fn copy<S>(
    &mut self,
    slot: usize,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<()>
  where
    S: Scorable + ?Sized;

  /// Sets the scorer to use in case a document's score is needed.
  ///
  /// # Arguments
  /// - `scorer`: Scorer instance to get the current hit's score, if
  ///   necessary.
  /// - `comparator`: The parent field comparator associated with this leaf comparator.
  ///
  /// # Errors
  /// Returns an error if an I/O error occurs.
  fn set_scorer<S>(&mut self, scorer: &mut S, comparator: &mut Self::FieldComparator) -> Result<()>
  where
    S: Scorable + ?Sized;

  type DocIdSetIteratorRef<'a>: DocIdSetIterator
  where
    Self: 'a;
  /// Returns a competitive iterator over documents stronger than already
  /// collected docs, or `None` if such an iterator is not available for
  /// the current comparator or segment.
  ///
  /// # Returns
  /// An iterator over competitive docs.
  ///
  /// # Arguments
  /// - `comparator`: The parent field comparator associated with this leaf comparator.
  fn competitive_iterator(
    &mut self,
    _comparator: &mut Self::FieldComparator,
  ) -> Result<Option<Self::DocIdSetIteratorRef<'_>>> {
    Ok(None)
  }

  /// Informs this leaf comparator that the hit's threshold is reached.
  ///
  /// This method is called from a collector when the hit's threshold is
  /// reached.
  ///
  /// # Arguments
  /// - `comparator`: The parent field comparator associated with this leaf comparator.
  fn set_hits_threshold_reached(&mut self, _comparator: &mut Self::FieldComparator) -> Result<()> {
    Ok(())
  }
}

pub type LeafFieldComparatorDocIdSetIterator<LR> = DocIdSetIteratorEnum3<
  DocComparatorIterator,
  NumericCompetitiveIterator<LR>,
  TermOrdValCompetitiveIterator<LR>,
>;
pub type LeafFieldComparatorDocIdSetIteratorRef<'a, LR> = DocIdSetIteratorEnum3<
  <DocLeafComparator as LeafFieldComparator>::DocIdSetIteratorRef<'a>,
  <DoubleLeafComparator<LR> as LeafFieldComparator>::DocIdSetIteratorRef<'a>,
  <TermOrdValLeafComparator<LR> as LeafFieldComparator>::DocIdSetIteratorRef<'a>,
>;

type SelectedDoubleLeaf<LR, D> = DoubleLeafComparator<LR, FieldDoubleValues<D, DoubleBitsDecoder>>;
type DoubleValuesLeaf<LR, D> = DoubleLeafComparator<LR, DoubleValuesHolder<D>>;
type DoubleFieldLeaf<LR, D> =
  DoubleValuesLeaf<LR, FieldDoubleValues<<LR as LeafReader>::NumericDocValues, D>>;
type CastFieldLeaf<LR, D> = LongLeafComparator<
  LR,
  LongDoubleValues<FieldDoubleValues<<LR as LeafReader>::NumericDocValues, D>>,
>;
type SortableCastFieldLeaf<LR, D> = LongLeafComparator<
  LR,
  SortableLongDoubleValues<FieldDoubleValues<<LR as LeafReader>::NumericDocValues, D>>,
>;
type TermFreqValues<LR> = TermFreqDoubleValues<TermsPosting<<LR as LeafReader>::Terms>>;
type FeatureValues<LR> = FeatureDoubleValues<TermsPosting<<LR as LeafReader>::Terms>>;

// The two distance comparators reuse the existing leaf/parent dispatch. Each
// row names the sorted, singleton and empty cursor variants for one shape.
// Keeping the two axes flat avoids a second shape switch in the document loop.
macro_rules! geo_3d_leaves {
  ($consumer:ident, $($args:tt)*) => {
    $consumer! {
      $($args)*
      Geo3DPointDistance Geo3DPointDistanceLeafComparator GeoDistanceSortShape geo_3d_distance {
        geo_degenerate_point::GeoDegeneratePoint => GeoDistanceDegeneratePoint, GeoDistanceDegeneratePointSingle, GeoDistanceDegeneratePointEmpty;
        geo_standard_circle::GeoStandardCircle => GeoDistanceStandardCircle, GeoDistanceStandardCircleSingle, GeoDistanceStandardCircleEmpty;
        geo_exact_circle::GeoExactCircle => GeoDistanceExactCircle, GeoDistanceExactCircleSingle, GeoDistanceExactCircleEmpty;
        geo_standard_path::GeoStandardPath => GeoDistanceStandardPath, GeoDistanceStandardPathSingle, GeoDistanceStandardPathEmpty;
        geo_degenerate_path::GeoDegeneratePath => GeoDistanceDegeneratePath, GeoDistanceDegeneratePathSingle, GeoDistanceDegeneratePathEmpty;
      }
      Geo3DPointOutsideDistance Geo3DPointOutsideDistanceLeafComparator GeoOutsideDistanceSortShape geo_3d_outside_distance {
        geo_rectangle::GeoRectangle => GeoOutsideRectangle, GeoOutsideRectangleSingle, GeoOutsideRectangleEmpty;
        geo_degenerate_point::GeoDegeneratePoint => GeoOutsideDegeneratePoint, GeoOutsideDegeneratePointSingle, GeoOutsideDegeneratePointEmpty;
        geo_degenerate_horizontal_line::GeoDegenerateHorizontalLine => GeoOutsideDegenerateHorizontalLine, GeoOutsideDegenerateHorizontalLineSingle, GeoOutsideDegenerateHorizontalLineEmpty;
        geo_degenerate_latitude_zone::GeoDegenerateLatitudeZone => GeoOutsideDegenerateLatitudeZone, GeoOutsideDegenerateLatitudeZoneSingle, GeoOutsideDegenerateLatitudeZoneEmpty;
        geo_degenerate_longitude_slice::GeoDegenerateLongitudeSlice => GeoOutsideDegenerateLongitudeSlice, GeoOutsideDegenerateLongitudeSliceSingle, GeoOutsideDegenerateLongitudeSliceEmpty;
        geo_degenerate_vertical_line::GeoDegenerateVerticalLine => GeoOutsideDegenerateVerticalLine, GeoOutsideDegenerateVerticalLineSingle, GeoOutsideDegenerateVerticalLineEmpty;
        geo_latitude_zone::GeoLatitudeZone => GeoOutsideLatitudeZone, GeoOutsideLatitudeZoneSingle, GeoOutsideLatitudeZoneEmpty;
        geo_longitude_slice::GeoLongitudeSlice => GeoOutsideLongitudeSlice, GeoOutsideLongitudeSliceSingle, GeoOutsideLongitudeSliceEmpty;
        geo_north_latitude_zone::GeoNorthLatitudeZone => GeoOutsideNorthLatitudeZone, GeoOutsideNorthLatitudeZoneSingle, GeoOutsideNorthLatitudeZoneEmpty;
        geo_north_rectangle::GeoNorthRectangle => GeoOutsideNorthRectangle, GeoOutsideNorthRectangleSingle, GeoOutsideNorthRectangleEmpty;
        geo_south_latitude_zone::GeoSouthLatitudeZone => GeoOutsideSouthLatitudeZone, GeoOutsideSouthLatitudeZoneSingle, GeoOutsideSouthLatitudeZoneEmpty;
        geo_south_rectangle::GeoSouthRectangle => GeoOutsideSouthRectangle, GeoOutsideSouthRectangleSingle, GeoOutsideSouthRectangleEmpty;
        geo_wide_degenerate_horizontal_line::GeoWideDegenerateHorizontalLine => GeoOutsideWideDegenerateHorizontalLine, GeoOutsideWideDegenerateHorizontalLineSingle, GeoOutsideWideDegenerateHorizontalLineEmpty;
        geo_wide_longitude_slice::GeoWideLongitudeSlice => GeoOutsideWideLongitudeSlice, GeoOutsideWideLongitudeSliceSingle, GeoOutsideWideLongitudeSliceEmpty;
        geo_wide_north_rectangle::GeoWideNorthRectangle => GeoOutsideWideNorthRectangle, GeoOutsideWideNorthRectangleSingle, GeoOutsideWideNorthRectangleEmpty;
        geo_wide_rectangle::GeoWideRectangle => GeoOutsideWideRectangle, GeoOutsideWideRectangleSingle, GeoOutsideWideRectangleEmpty;
        geo_wide_south_rectangle::GeoWideSouthRectangle => GeoOutsideWideSouthRectangle, GeoOutsideWideSouthRectangleSingle, GeoOutsideWideSouthRectangleEmpty;
        geo_world::GeoWorld => GeoOutsideWorld, GeoOutsideWorldSingle, GeoOutsideWorldEmpty;
        geo_standard_circle::GeoStandardCircle => GeoOutsideStandardCircle, GeoOutsideStandardCircleSingle, GeoOutsideStandardCircleEmpty;
        geo_exact_circle::GeoExactCircle => GeoOutsideExactCircle, GeoOutsideExactCircleSingle, GeoOutsideExactCircleEmpty;
        geo_standard_path::GeoStandardPath => GeoOutsideStandardPath, GeoOutsideStandardPathSingle, GeoOutsideStandardPathEmpty;
        geo_degenerate_path::GeoDegeneratePath => GeoOutsideDegeneratePath, GeoOutsideDegeneratePathSingle, GeoOutsideDegeneratePathEmpty;
        geo_composite_polygon::GeoCompositePolygon => GeoOutsideCompositePolygon, GeoOutsideCompositePolygonSingle, GeoOutsideCompositePolygonEmpty;
        geo_convex_polygon::GeoConvexPolygon => GeoOutsideConvexPolygon, GeoOutsideConvexPolygonSingle, GeoOutsideConvexPolygonEmpty;
        geo_concave_polygon::GeoConcavePolygon => GeoOutsideConcavePolygon, GeoOutsideConcavePolygonSingle, GeoOutsideConcavePolygonEmpty;
        geo_complex_polygon::GeoComplexPolygon => GeoOutsideComplexPolygon, GeoOutsideComplexPolygonSingle, GeoOutsideComplexPolygonEmpty;
        geo_s2_shape::GeoS2Shape => GeoOutsideS2Shape, GeoOutsideS2ShapeSingle, GeoOutsideS2ShapeEmpty;
      }
    }
  };
}

macro_rules! define_leaf_field_comparators {
  (
    { $($other:tt)* }
    $($parent:ident $leaf:ident $shape_enum:ident $constructor:ident {
      $($module:ident::$shape:ident => $sorted:ident, $single:ident, $empty:ident;)+
    })+
  ) => {
    pub enum LeafFieldComparatorEnum<LR: LeafReader> {
      $($other)*
      $($(
        $sorted($leaf<LR::SortedNumericDocValues, geom::$module::$shape>),
        $single($leaf<SingletonSortedNumericDocValues<LR::NumericDocValues>, geom::$module::$shape>),
        $empty($leaf<SingletonSortedNumericDocValues<EmptyNumeric>, geom::$module::$shape>),
      )+)+
    }

    impl<LR: LeafReader> LeafFieldComparatorEnum<LR> {
      $(
        // Select the shape once per leaf. Moving the cursor preserves its
        // position and shares the geometry without borrowing the parent.
        pub(crate) fn $constructor(shape: &$shape_enum, values: SortedNumeric<LR>) -> Self {
          match shape {
            $($shape_enum::$shape(s) => {
              let distance_shape = Arc::clone(s);
              match values {
                SortedNumericDocValuesEnum3WithEmpty::A(current_docs) => {
                  Self::$sorted($leaf { current_docs, distance_shape })
                },
                SortedNumericDocValuesEnum3WithEmpty::B(current_docs) => {
                  Self::$single($leaf { current_docs, distance_shape })
                },
                SortedNumericDocValuesEnum3WithEmpty::C(current_docs) => {
                  Self::$empty($leaf { current_docs, distance_shape })
                },
              }
            },)+
          }
        }
      )+
    }
  };
}

geo_3d_leaves!(define_leaf_field_comparators, {
  Relevance(RelevanceLeafComparator),
  Doc(DocLeafComparator),
  Double(DoubleLeafComparator<LR>),
  DoubleField(DoubleFieldLeaf<LR, DoubleBitsDecoder>),
  FloatField(DoubleFieldLeaf<LR, FloatBitsDecoder>),
  LongField(DoubleFieldLeaf<LR, LongToDoubleDecoder>),
  CustomField(DoubleFieldLeaf<LR, LongToDoubleFunction>),
  TermFreq(DoubleValuesLeaf<LR, TermFreqValues<LR>>),
  Feature(DoubleValuesLeaf<LR, FeatureValues<LR>>),
  Constant(DoubleValuesLeaf<LR, ConstantDoubleValues>),
  Scores(DoubleValuesLeaf<LR, ScoresDoubleValues>),
  EmptyDouble(DoubleValuesLeaf<LR, EmptyDoubleValues>),
  QueryValues(DoubleValuesLeaf<LR, Box<dyn DoubleValues>>),
  DoubleSelectedSingle(
    SelectedDoubleLeaf<
      LR,
      FilterNumericDocValuesImpl2<<SortedNumeric<LR> as SortedNumericDocValues>::NumericDocValues>,
    >,
  ),
  DoubleSelectedMin(
    SelectedDoubleLeaf<LR, FilterNumericDocValuesImpl2<NumericMin<LR::SortedNumericDocValues>>>,
  ),
  DoubleSelectedMax(
    SelectedDoubleLeaf<LR, FilterNumericDocValuesImpl2<NumericMax<LR::SortedNumericDocValues>>>,
  ),
  Float(FloatLeafComparator<LR>),
  FloatSelectedSingle(
    FloatLeafComparator<
      LR,
      FilterNumericDocValuesImpl1<
        <LR::SortedNumericDocValues as SortedNumericDocValues>::NumericDocValues,
      >,
    >,
  ),
  FloatSelectedNumeric(FloatLeafComparator<LR, FilterNumericDocValuesImpl1<LR::NumericDocValues>>),
  FloatSelectedEmpty(FloatLeafComparator<LR, FilterNumericDocValuesImpl1<EmptyNumeric>>),
  FloatSelectedMin(
    FloatLeafComparator<LR, FilterNumericDocValuesImpl1<NumericMin<LR::SortedNumericDocValues>>>,
  ),
  FloatSelectedMax(
    FloatLeafComparator<LR, FilterNumericDocValuesImpl1<NumericMax<LR::SortedNumericDocValues>>>,
  ),
  Int(IntLeafComparator<LR>),
  IntSelectedSingleton(
    IntLeafComparator<LR, <LR::SortedNumericDocValues as SortedNumericDocValues>::NumericDocValues>,
  ),
  IntSelectedNumeric(IntLeafComparator<LR, LR::NumericDocValues>),
  IntSelectedEmpty(IntLeafComparator<LR, EmptyNumeric>),
  IntSelectedMin(IntLeafComparator<LR, NumericMin<LR::SortedNumericDocValues>>),
  IntSelectedMax(IntLeafComparator<LR, NumericMax<LR::SortedNumericDocValues>>),
  FeatureSort(FeatureLeafComparator<TermsPosting<LR::Terms>>),
  ValueSource(ValueSourceLeafComparator<LeafFunctionValues<LR>>),
  #[cfg(test)]
  Elevation(
    crate::test::core::search::test_elevation_comparator::ElevationLeafComparator<
      crate::core::index::doc_values::Sorted<LR>,
    >,
  ),
  LatLonPointDistance(LatLonPointDistanceLeafComparator<SortedNumeric<LR>>),
  Long(LongLeafComparator<LR>),
  LongConstant(LongLeafComparator<LR, ConstantLongValues>),
  CastDoubleField(CastFieldLeaf<LR, DoubleBitsDecoder>),
  CastFloatField(CastFieldLeaf<LR, FloatBitsDecoder>),
  CastLongField(CastFieldLeaf<LR, LongToDoubleDecoder>),
  CastCustomField(CastFieldLeaf<LR, LongToDoubleFunction>),
  CastTermFreq(LongLeafComparator<LR, LongDoubleValues<TermFreqValues<LR>>>),
  CastFeature(LongLeafComparator<LR, LongDoubleValues<FeatureValues<LR>>>),
  CastConstant(LongLeafComparator<LR, LongDoubleValues<ConstantDoubleValues>>),
  CastScores(LongLeafComparator<LR, LongDoubleValues<ScoresDoubleValues>>),
  CastEmpty(LongLeafComparator<LR, LongDoubleValues<EmptyDoubleValues>>),
  SortableCastDoubleField(SortableCastFieldLeaf<LR, DoubleBitsDecoder>),
  SortableCastFloatField(SortableCastFieldLeaf<LR, FloatBitsDecoder>),
  SortableCastLongField(SortableCastFieldLeaf<LR, LongToDoubleDecoder>),
  SortableCastCustomField(SortableCastFieldLeaf<LR, LongToDoubleFunction>),
  SortableCastTermFreq(LongLeafComparator<LR, SortableLongDoubleValues<TermFreqValues<LR>>>),
  SortableCastFeature(LongLeafComparator<LR, SortableLongDoubleValues<FeatureValues<LR>>>),
  SortableCastConstant(LongLeafComparator<LR, SortableLongDoubleValues<ConstantDoubleValues>>),
  SortableCastScores(LongLeafComparator<LR, SortableLongDoubleValues<ScoresDoubleValues>>),
  SortableCastEmpty(LongLeafComparator<LR, SortableLongDoubleValues<EmptyDoubleValues>>),
  LongQueryValues(LongLeafComparator<LR, LongDoubleValues<Box<dyn DoubleValues>>>),
  LongSelectedSingleton(
    LongLeafComparator<
      LR,
      <LR::SortedNumericDocValues as SortedNumericDocValues>::NumericDocValues,
    >,
  ),
  LongSelectedNumeric(LongLeafComparator<LR, LR::NumericDocValues>),
  LongSelectedEmpty(LongLeafComparator<LR, EmptyNumeric>),
  LongSelectedMin(LongLeafComparator<LR, NumericMin<LR::SortedNumericDocValues>>),
  LongSelectedMax(LongLeafComparator<LR, NumericMax<LR::SortedNumericDocValues>>),
  TermVal(TermValLeafComparator<Binary<LR>>),
  TermOrdVal(TermOrdValLeafComparator<LR>),
  TermOrdSorted(TermOrdValLeafComparator<LR, Sorted<LR>>),
  TermOrdSetSingleton(
    TermOrdValLeafComparator<LR, <SortedSet<LR> as SortedSetDocValues>::SortedDocValues>,
  ),
  TermOrdSetMin(TermOrdValLeafComparator<LR, MinValue<SortedSet<LR>>>),
  TermOrdSetMax(TermOrdValLeafComparator<LR, MaxValue<SortedSet<LR>>>),
  TermOrdSetMiddleMin(TermOrdValLeafComparator<LR, MiddleMinValue<SortedSet<LR>>>),
  TermOrdSetMiddleMax(TermOrdValLeafComparator<LR, MiddleMaxValue<SortedSet<LR>>>),
  XYPointDistance(XYPointDistanceLeafComparator<SortedNumeric<LR>>),
  TermOrdSetEmpty(TermOrdValLeafComparator<LR, EmptySorted>),
  BlockJoin(BlockJoinLeafComparator<LR>),
});

// Wrapped parents expose the same concrete comparator through their `base` field.
macro_rules! dispatch_comparator_pair {
  ($leaf:expr, $field:expr, |$leaf_cmp:ident, $field_cmp:ident| $body:expr) => {
    dispatch_comparator_pair!($leaf, $field, |$leaf_cmp, $field_cmp| $body, values = $body)
  };
  ($leaf:expr, $field:expr, |$leaf_cmp:ident, $field_cmp:ident| $body:expr, values = $values:expr) => {
    // Score-dependent and opaque sources keep the caller's scorer. Only the
    // concrete value-only pairs below can share compare and copy across scorers.
    geo_3d_leaves!(dispatch_comparator_pair, @pairs {
      ($leaf, $field, $leaf_cmp, $field_cmp, $body, $values);
      Doc => Doc,
      Double => Double,
      DoubleField => Double,
      FloatField => Double,
      LongField => Double,
      CustomField => Double,
      TermFreq => Double,
      Feature => Double,
      Constant => Double,
      EmptyDouble => Double,
      Double => SortedNumericDouble.base,
      DoubleSelectedSingle => SortedNumericDouble.base,
      DoubleSelectedMin => SortedNumericDouble.base,
      DoubleSelectedMax => SortedNumericDouble.base,
      Float => Float,
      Float => SortedNumericFloat.base,
      FloatSelectedSingle => SortedNumericFloat.base,
      FloatSelectedNumeric => SortedNumericFloat.base,
      FloatSelectedEmpty => SortedNumericFloat.base,
      FloatSelectedMin => SortedNumericFloat.base,
      FloatSelectedMax => SortedNumericFloat.base,
      Int => Int,
      Int => SortedNumericInt.base,
      IntSelectedSingleton => SortedNumericInt.base,
      IntSelectedNumeric => SortedNumericInt.base,
      IntSelectedEmpty => SortedNumericInt.base,
      IntSelectedMin => SortedNumericInt.base,
      IntSelectedMax => SortedNumericInt.base,
      Long => Long,
      LongSelectedNumeric => Long,
      LongSelectedEmpty => Long,
      LongConstant => Long,
      CastDoubleField => Long,
      CastFloatField => Long,
      CastLongField => Long,
      CastCustomField => Long,
      CastTermFreq => Long,
      CastFeature => Long,
      CastConstant => Long,
      CastEmpty => Long,
      SortableCastDoubleField => Long,
      SortableCastFloatField => Long,
      SortableCastLongField => Long,
      SortableCastCustomField => Long,
      SortableCastTermFreq => Long,
      SortableCastFeature => Long,
      SortableCastConstant => Long,
      SortableCastEmpty => Long,
      Long => SortedNumericLong.base,
      LongSelectedSingleton => SortedNumericLong.base,
      LongSelectedNumeric => SortedNumericLong.base,
      LongSelectedEmpty => SortedNumericLong.base,
      LongSelectedMin => SortedNumericLong.base,
      LongSelectedMax => SortedNumericLong.base,
      TermVal => TermVal,
      TermOrdVal => TermOrdValue,
      TermOrdSorted => TermOrdValue,
      TermOrdVal => SortedDocValuesTermOrdVal.base,
      TermOrdSetSingleton => SortedDocValuesTermOrdVal.base,
      TermOrdSetEmpty => SortedDocValuesTermOrdVal.base,
      TermOrdSetMin => SortedDocValuesTermOrdVal.base,
      TermOrdSetMax => SortedDocValuesTermOrdVal.base,
      TermOrdSetMiddleMin => SortedDocValuesTermOrdVal.base,
      TermOrdSetMiddleMax => SortedDocValuesTermOrdVal.base,
      FeatureSort => Feature,
      LatLonPointDistance => LatLonPointDistance,
      XYPointDistance => XYPointDistance,
    } {
      String => StringMin, StringMax, StringEmpty;
      Int => IntMin, IntMax, IntEmpty;
      Long => LongMin, LongMax, LongEmpty;
      Float => FloatMin, FloatMax, FloatEmpty;
      Double => DoubleMin, DoubleMax, DoubleEmpty;
    })
  };
  (@pairs {($leaf:expr, $field:expr, $leaf_cmp:ident, $field_cmp:ident, $body:expr, $values:expr);
   $($leaf_variant:ident => $field_variant:ident $(.$base:ident)?),+ $(,)? }
   { $($join_parent:ident => $($join_leaf:ident),+;)+ }
   $($parent:ident $leaf_kind:ident $shape_enum:ident $constructor:ident {
      $($module:ident::$shape:ident => $sorted:ident, $single:ident, $empty:ident;)+
    })+
  ) => {
    match ($leaf, $field) {
      #[cfg(test)]
      (LeafFieldComparatorEnum::Elevation($leaf_cmp),FieldComparatorEnum::Elevation($field_cmp)) => $body,
      (LeafFieldComparatorEnum::Relevance($leaf_cmp), FieldComparatorEnum::Relevance($field_cmp)) => $body,
      (LeafFieldComparatorEnum::Scores($leaf_cmp), FieldComparatorEnum::Double($field_cmp)) => $body,
      (LeafFieldComparatorEnum::QueryValues($leaf_cmp), FieldComparatorEnum::Double($field_cmp)) => $body,
      (LeafFieldComparatorEnum::CastScores($leaf_cmp), FieldComparatorEnum::Long($field_cmp)) => $body,
      (LeafFieldComparatorEnum::SortableCastScores($leaf_cmp), FieldComparatorEnum::Long($field_cmp)) => $body,
      (LeafFieldComparatorEnum::LongQueryValues($leaf_cmp), FieldComparatorEnum::Long($field_cmp)) => $body,
      (LeafFieldComparatorEnum::ValueSource($leaf_cmp), FieldComparatorEnum::ValueSource($field_cmp)) => $body,
      $(
        (LeafFieldComparatorEnum::$leaf_variant($leaf_cmp), FieldComparatorEnum::$field_variant(field)) => {
          let $field_cmp = dispatch_comparator_pair!(@parent field $(.$base)?);
          $values
        },
      )+
      // Bind the concrete Join pair here, before calling the leaf method.
      $($(
        (LeafFieldComparatorEnum::BlockJoin(BlockJoinLeafComparator::$join_leaf($leaf_cmp)),
         FieldComparatorEnum::BlockJoin(BlockJoinComparator::$join_parent(field))) => {
          let $field_cmp = &mut field.base;
          $values
        },
      )+)+
      $($(
        (LeafFieldComparatorEnum::$sorted($leaf_cmp), FieldComparatorEnum::$parent($field_cmp)) => $values,
        (LeafFieldComparatorEnum::$single($leaf_cmp), FieldComparatorEnum::$parent($field_cmp)) => $values,
        (LeafFieldComparatorEnum::$empty($leaf_cmp), FieldComparatorEnum::$parent($field_cmp)) => $values,
      )+)+
      _ => Err(LuceneError::illegal_state("Mismatched comparator types")),
    }
  };
  (@parent $field:ident .$base:ident) => { &mut $field.$base };
  (@parent $field:ident) => { $field };
}

impl<LR> LeafFieldComparator for LeafFieldComparatorEnum<LR>
where
  LR: LeafReader,
{
  type FieldComparator = FieldComparatorEnum;

  fn set_bottom(&mut self, slot: usize, comparator: &mut Self::FieldComparator) -> Result<()> {
    dispatch_comparator_pair!(self, comparator, |leaf, field| {
      leaf.set_bottom(slot, field)
    })
  }

  #[inline(always)]
  fn compare_bottom<S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    dispatch_comparator_pair!(
      self,
      comparator,
      |leaf, field| leaf.compare_bottom(doc, scorer, field),
      values = leaf.compare_bottom(doc, &mut DummyScorable, field)
    )
  }

  fn compare_top<S>(
    &mut self,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<i32>
  where
    S: Scorable + ?Sized,
  {
    dispatch_comparator_pair!(
      self,
      comparator,
      |leaf, field| leaf.compare_top(doc, scorer, field),
      values = leaf.compare_top(doc, &mut DummyScorable, field)
    )
  }

  fn copy<S>(
    &mut self,
    slot: usize,
    doc: i32,
    scorer: &mut S,
    comparator: &mut Self::FieldComparator,
  ) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    dispatch_comparator_pair!(
      self,
      comparator,
      |leaf, field| leaf.copy(slot, doc, scorer, field),
      values = leaf.copy(slot, doc, &mut DummyScorable, field)
    )
  }

  fn set_scorer<S>(&mut self, scorer: &mut S, comparator: &mut Self::FieldComparator) -> Result<()>
  where
    S: Scorable + ?Sized,
  {
    dispatch_comparator_pair!(self, comparator, |leaf, field| {
      leaf.set_scorer(scorer, field)
    })
  }

  type DocIdSetIteratorRef<'a>
    = LeafFieldComparatorDocIdSetIteratorRef<'a, LR>
  where
    LR: 'a;

  #[inline(always)]
  fn competitive_iterator(
    &mut self,
    comparator: &mut Self::FieldComparator,
  ) -> Result<Option<Self::DocIdSetIteratorRef<'_>>> {
    match (self, comparator) {
      (Self::Relevance(_comparator), FieldComparatorEnum::Relevance(_c)) => Ok(None),
      (Self::Doc(comparator), FieldComparatorEnum::Doc(c)) => comparator
        .competitive_iterator(c)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::A)),
      (
        Self::DoubleField(_)
        | Self::FloatField(_)
        | Self::LongField(_)
        | Self::CustomField(_)
        | Self::TermFreq(_)
        | Self::Feature(_)
        | Self::Constant(_)
        | Self::Scores(_)
        | Self::EmptyDouble(_)
        | Self::QueryValues(_),
        FieldComparatorEnum::Double(_),
      ) => Ok(None),
      (Self::Double(comparator), FieldComparatorEnum::Double(c)) => comparator
        .competitive_iterator(c)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::Double(comparator), FieldComparatorEnum::SortedNumericDouble(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::DoubleSelectedSingle(comparator), FieldComparatorEnum::SortedNumericDouble(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::DoubleSelectedMin(comparator), FieldComparatorEnum::SortedNumericDouble(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::DoubleSelectedMax(comparator), FieldComparatorEnum::SortedNumericDouble(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::Float(comparator), FieldComparatorEnum::Float(c)) => comparator
        .competitive_iterator(c)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::Float(comparator), FieldComparatorEnum::SortedNumericFloat(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::FloatSelectedSingle(comparator), FieldComparatorEnum::SortedNumericFloat(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::FloatSelectedNumeric(comparator), FieldComparatorEnum::SortedNumericFloat(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::FloatSelectedEmpty(comparator), FieldComparatorEnum::SortedNumericFloat(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::FloatSelectedMin(comparator), FieldComparatorEnum::SortedNumericFloat(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::FloatSelectedMax(comparator), FieldComparatorEnum::SortedNumericFloat(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::Int(comparator), FieldComparatorEnum::Int(c)) => comparator
        .competitive_iterator(c)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::Int(comparator), FieldComparatorEnum::SortedNumericInt(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::IntSelectedSingleton(comparator), FieldComparatorEnum::SortedNumericInt(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::IntSelectedNumeric(comparator), FieldComparatorEnum::SortedNumericInt(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::IntSelectedEmpty(comparator), FieldComparatorEnum::SortedNumericInt(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::IntSelectedMin(comparator), FieldComparatorEnum::SortedNumericInt(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::IntSelectedMax(comparator), FieldComparatorEnum::SortedNumericInt(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (
        Self::LongSelectedNumeric(_)
        | Self::LongSelectedEmpty(_)
        | Self::LongConstant(_)
        | Self::CastDoubleField(_)
        | Self::CastFloatField(_)
        | Self::CastLongField(_)
        | Self::CastCustomField(_)
        | Self::CastTermFreq(_)
        | Self::CastFeature(_)
        | Self::CastConstant(_)
        | Self::CastScores(_)
        | Self::CastEmpty(_)
        | Self::SortableCastDoubleField(_)
        | Self::SortableCastFloatField(_)
        | Self::SortableCastLongField(_)
        | Self::SortableCastCustomField(_)
        | Self::SortableCastTermFreq(_)
        | Self::SortableCastFeature(_)
        | Self::SortableCastConstant(_)
        | Self::SortableCastScores(_)
        | Self::SortableCastEmpty(_)
        | Self::LongQueryValues(_),
        FieldComparatorEnum::Long(_),
      ) => Ok(None),
      (Self::Long(comparator), FieldComparatorEnum::Long(c)) => comparator
        .competitive_iterator(c)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::Long(comparator), FieldComparatorEnum::SortedNumericLong(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::LongSelectedSingleton(comparator), FieldComparatorEnum::SortedNumericLong(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::LongSelectedNumeric(comparator), FieldComparatorEnum::SortedNumericLong(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::LongSelectedEmpty(comparator), FieldComparatorEnum::SortedNumericLong(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::B))
      },
      (Self::LongSelectedMin(comparator), FieldComparatorEnum::SortedNumericLong(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::LongSelectedMax(comparator), FieldComparatorEnum::SortedNumericLong(c)) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::B)),
      (Self::TermVal(_comparator), FieldComparatorEnum::TermVal(_c)) => Ok(None),
      (Self::TermOrdVal(comparator), FieldComparatorEnum::TermOrdValue(c)) => comparator
        .competitive_iterator(c)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::C)),
      (Self::TermOrdSorted(comparator), FieldComparatorEnum::TermOrdValue(c)) => comparator
        .competitive_iterator(c)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::C)),

      (Self::TermOrdVal(comparator), FieldComparatorEnum::SortedDocValuesTermOrdVal(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::C))
      },
      (
        Self::TermOrdSetSingleton(comparator),
        FieldComparatorEnum::SortedDocValuesTermOrdVal(c),
      ) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::C)),
      (Self::TermOrdSetEmpty(comparator), FieldComparatorEnum::SortedDocValuesTermOrdVal(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::C))
      },
      (Self::TermOrdSetMin(comparator), FieldComparatorEnum::SortedDocValuesTermOrdVal(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::C))
      },
      (Self::TermOrdSetMax(comparator), FieldComparatorEnum::SortedDocValuesTermOrdVal(c)) => {
        comparator
          .competitive_iterator(&mut c.base)
          .map(|opt| opt.map(DocIdSetIteratorEnum3::C))
      },
      (
        Self::TermOrdSetMiddleMin(comparator),
        FieldComparatorEnum::SortedDocValuesTermOrdVal(c),
      ) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::C)),
      (
        Self::TermOrdSetMiddleMax(comparator),
        FieldComparatorEnum::SortedDocValuesTermOrdVal(c),
      ) => comparator
        .competitive_iterator(&mut c.base)
        .map(|opt| opt.map(DocIdSetIteratorEnum3::C)),
      (Self::LatLonPointDistance(_comparator), FieldComparatorEnum::LatLonPointDistance(_c)) => {
        Ok(None)
      },
      (Self::XYPointDistance(_comparator), FieldComparatorEnum::XYPointDistance(_c)) => Ok(None),
      _ => Ok(None),
    }
  }

  fn set_hits_threshold_reached(&mut self, comparator: &mut Self::FieldComparator) -> Result<()> {
    dispatch_comparator_pair!(self, comparator, |leaf, field| {
      leaf.set_hits_threshold_reached(field)
    })
  }
}
