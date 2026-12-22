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
use super::multi_function;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use crate::queries::function::docvalues::float_doc_values::FloatDocValues;
use crate::queries::function::function_values::{
  FloatRange, FunctionValues, LeafFunctionValues, ValueFiller,
};
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::value_source_scorer::ValueSourceScorer;
use std::marker::PhantomData;

/// Base behavior for float functions of multiple arguments.
pub trait MultiFloatFunction: ValueSource {
  fn name() -> &'static str;

  fn func<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<f32>;

  /// By default, a document has a value only if all arguments have a value.
  fn exists<V: FunctionValues>(doc: i32, values: &mut [V]) -> Result<bool> {
    multi_function::all_exists(doc, values)
  }
}

pub type LeafMultiFloatValues<F, LR> = MultiFloatValues<F, LeafFunctionValues<LR>>;

pub struct MultiFloatValues<F, V> {
  values: Vec<V>,
  function: PhantomData<F>,
}

impl<F, V> MultiFloatValues<F, V> {
  pub(super) fn new(values: Vec<V>) -> Self {
    Self {
      values,
      function: PhantomData,
    }
  }
}

impl<F: MultiFloatFunction, V: FunctionValues> FloatDocValues for MultiFloatValues<F, V> {
  fn float_val(values: &mut Self, doc: i32) -> Result<f32> {
    F::func(doc, &mut values.values)
  }
}

impl<F: MultiFloatFunction, V: FunctionValues> FunctionValues for MultiFloatValues<F, V> {
  type Object = f32;
  type RangeScorer = ValueSourceScorer<Self, FloatRange>;

  fn byte_val(&mut self, doc: i32) -> Result<i8> {
    Ok(self.float_val(doc)? as i32 as i8)
  }

  fn short_val(&mut self, doc: i32) -> Result<i16> {
    Ok(self.float_val(doc)? as i32 as i16)
  }

  fn float_val(&mut self, doc: i32) -> Result<f32> {
    FloatDocValues::float_val(self, doc)
  }

  fn int_val(&mut self, doc: i32) -> Result<i32> {
    Ok(self.float_val(doc)? as i32)
  }

  fn long_val(&mut self, doc: i32) -> Result<i64> {
    Ok(self.float_val(doc)? as i64)
  }

  fn bool_val(&mut self, doc: i32) -> Result<bool> {
    Ok(self.float_val(doc)? != 0.0)
  }

  fn double_val(&mut self, doc: i32) -> Result<f64> {
    Ok(self.float_val(doc)? as f64)
  }

  fn str_val(&mut self, doc: i32) -> Result<Option<String>> {
    Ok(Some(format_java_float(self.float_val(doc)?)))
  }

  fn exists(&mut self, doc: i32) -> Result<bool> {
    F::exists(doc, &mut self.values)
  }

  fn object_val(&mut self, doc: i32) -> Result<Option<f32>> {
    if self.exists(doc)? {
      Ok(Some(self.float_val(doc)?))
    } else {
      Ok(None)
    }
  }

  fn to_string(&mut self, doc: i32) -> Result<String> {
    multi_function::to_string(F::name(), &mut self.values, doc)
  }

  fn get_range_scorer<LR: LeafReader>(
    self,
    reader_context: &LeafReaderContext<LR>,
    lower_val: Option<&str>,
    upper_val: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self::RangeScorer> {
    FloatRange::get_range_scorer(
      self,
      reader_context,
      lower_val,
      upper_val,
      include_lower,
      include_upper,
    )
  }

  fn get_value_filler(&mut self) -> impl ValueFiller {
    FloatDocValues::get_value_filler(self)
  }
}

#[cfg(not(test))]
#[expect(
  clippy::upper_case_acronyms,
  reason = "Generated scorer variants mirror the public FunctionValuesEnum::IDF variant."
)]
pub(crate) mod bulk {
  use super::super::byte_knn_vector_field_source::ByteKnnVectorFieldSource;
  use super::super::byte_vector_similarity_function::ByteVectorSimilarityFunction;
  use super::super::bytes_ref_field_source::BytesRefFieldValues;
  use super::super::const_knn_byte_vector_value_source::ConstKnnByteVectorValueSource;
  use super::super::const_knn_float_value_source::ConstKnnFloatValueSource;
  use super::super::const_value_source::ConstValues;
  use super::super::def_function::DefValues;
  use super::super::div_float_function::DivFloatFunction;
  use super::super::doc_freq_value_source::{ConstDoubleDocValues, ConstIntDocValues};
  use super::super::double_const_value_source::DoubleConstValues;
  use super::super::double_field_source::{DoubleFieldSource, DoubleFieldValues};
  use super::super::dual_float_function::{DualFloatFunction, DualFloatValues};
  use super::super::enum_field_source::EnumFieldValues;
  use super::super::float_field_source::{FloatFieldSource, FloatFieldValues};
  use super::super::float_knn_vector_field_source::FloatKnnVectorFieldSource;
  use super::super::float_vector_similarity_function::FloatVectorSimilarityFunction;
  use super::super::if_function::IfValues;
  use super::super::int_field_source::{IntFieldSource, IntFieldValues};
  use super::super::join_doc_freq_value_source::JoinDocFreqValues;
  use super::super::linear_float_function::LinearFloatValues;
  use super::super::literal_value_source::LiteralValues;
  use super::super::long_field_source::{LongFieldSource, LongFieldValues};
  use super::super::max_float_function::MaxFloatFunction;
  use super::super::min_float_function::MinFloatFunction;
  use super::super::multi_valued_double_field_source::MultiValuedDoubleFieldSource;
  use super::super::multi_valued_float_field_source::MultiValuedFloatFieldSource;
  use super::super::multi_valued_int_field_source::MultiValuedIntFieldSource;
  use super::super::multi_valued_long_field_source::MultiValuedLongFieldSource;
  use super::super::norm_value_source::NormValues;
  use super::super::pow_float_function::PowFloatFunction;
  use super::super::product_float_function::ProductFloatFunction;
  use super::super::range_map_float_function::RangeMapFloatValues;
  use super::super::reciprocal_float_function::ReciprocalFloatValues;
  use super::super::scale_float_function::ScaleFloatValues;
  use super::super::sum_float_function::SumFloatFunction;
  use super::super::term_freq_value_source::TermFreqValues;
  use super::super::tf_value_source::TFValues;
  use super::super::total_term_freq_value_source::TotalTermFreqValues;
  use super::super::vector_field_function::VectorFieldFunction;
  use super::super::vector_similarity_function::VectorSimilarityValues;
  use super::super::vector_value_source::VectorValues;
  use super::{MultiFloatFunction, MultiFloatValues};

  use crate::core::index::binary_doc_values::BinaryDocValues;
  use crate::core::index::byte_vector_values::ByteVectorValues;
  use crate::core::index::float_vector_values::FloatVectorValues;
  use crate::core::index::numeric_doc_values::NumericDocValues;
  use crate::core::index::sorted_doc_values::SortedDocValues;
  use crate::core::index::terms::Terms;
  use crate::core::index::vector_similarity_function::{
    CosineSimilarity, DotProductSimilarity, EuclideanSimilarity, MaximumInnerProductSimilarity,
    VectorSimilarityFunction as Similarity,
  };
  use crate::core::search::bulk_scorer::{BulkScorer, BulkScorerEnum4};
  use crate::core::search::leaf_collector::LeafCollector;
  use crate::core::search::sorted_numeric_selector::{
    FilterNumericDocValuesImpl1, FilterNumericDocValuesImpl2,
  };
  use crate::core::search::weight::DefaultBulkScorer;
  use crate::core::util::bits::Bits;
  use crate::core::util::error::lucene_error::Result;
  use crate::queries::function::function_query::AllScorer;
  use crate::queries::function::function_values::{
    FloatRange, FunctionValuesEnum, function_value_types,
  };
  use crate::queries::function::value_source_scorer::ValueSourceScorer;

  impl<F, V> MultiFloatValues<F, V> {
    fn first_if_same_type(&self) -> Option<&V> {
      super::super::multi_function::first_if_same_type(&self.values)
    }

    fn map_args<W>(self, map: impl FnMut(V) -> W) -> MultiFloatValues<F, W> {
      MultiFloatValues::new(self.values.into_iter().map(map).collect())
    }
  }

  // FunctionQuery and FunctionRangeQuery keep their existing scorers. When a scorer
  // is consumed for bulk scoring, select the argument type before visiting any docs.
  // Values are moved, never reopened or reordered. Nested functions keep their own
  // argument lists, so the number of types does not depend on nesting depth.
  type RangeScorer<V> = ValueSourceScorer<V, FloatRange>;

  macro_rules! float_bulk_scorer {
    ($name:ident, [$($f:ident: $function:ident)?], $( $variant:ident: $bulk:ty, )+) => {
      pub(crate) enum $name<$($f,)? N, M, B, S, T: Terms, Norm, BV: ByteVectorValues, FV: FloatVectorValues> {
        $( $variant($bulk), )+
      }

      impl<$($f: $function,)? N: NumericDocValues, M: NumericDocValues, B: BinaryDocValues, S: SortedDocValues, T: Terms, Norm: NumericDocValues, BV: ByteVectorValues, FV: FloatVectorValues>
        BulkScorer for $name<$($f,)? N, M, B, S, T, Norm, BV, FV> {
        fn score<C: LeafCollector, AB: Bits + ?Sized>(
          &mut self, collector: &mut C, accept_docs: Option<&AB>, min: i32, max: i32,
        ) -> Result<i32> {
          match self {
            $( Self::$variant(bulk) => bulk.score(collector, accept_docs, min, max), )+
          }
        }

        fn cost(&mut self) -> Result<i64> {
          match self {
            $( Self::$variant(bulk) => bulk.cost(), )+
          }
        }
      }
    };
  }

  macro_rules! typed_bulk_scorer {
    ($scorer:ident, $variant:ident, $unpack:expr) => {{
      let typed = $scorer.map_values(|values| {
        values.map_args(|arg| {
          let FunctionValuesEnum::$variant(value) = arg else {
            unreachable!()
          };
          ($unpack)(value)
        })
      });
      Self::$variant(DefaultBulkScorer::new(typed))
    }};
  }

  macro_rules! multi_float_bulk_scorer {
    ($name:ident, $scorer:ident, $function:ident, $values:ident,
     $( $variant:ident: $ty:ty => $unpack:expr, )+) => {
      multi_float_bulk_scorer!(@impl $name, $scorer, [F: $function],
        $values<F, FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>>,
        $( $variant: $values<F, $ty> => $unpack, )+
      );
    };
    ($name:ident, $scorer:ident, $values:ident,
     $( $variant:ident: $ty:ty => $unpack:expr, )+) => {
      multi_float_bulk_scorer!(@impl $name, $scorer, [],
        $values<FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>>,
        $( $variant: $values<$ty> => $unpack, )+
      );
    };
    (@impl $name:ident, $scorer:ident, [$($f:ident: $function:ident)?], $args:ty,
     $( $variant:ident: $ty:ty => $unpack:expr, )+) => {
      float_bulk_scorer!($name, [$($f: $function)?],
        $( $variant: DefaultBulkScorer<$scorer<$ty>>, )+
        Other: DefaultBulkScorer<$scorer<$args>>,
      );

      impl<$($f: $function,)? N: NumericDocValues, M: NumericDocValues, B: BinaryDocValues, S: SortedDocValues, T: Terms, Norm: NumericDocValues, BV: ByteVectorValues, FV: FloatVectorValues>
        From<$scorer<$args>> for $name<$($f,)? N, M, B, S, T, Norm, BV, FV>
      {
        fn from(mut scorer: $scorer<$args>) -> Self {
          match scorer.values_mut().first_if_same_type() {
            $( Some(FunctionValuesEnum::$variant(_)) => {
              typed_bulk_scorer!(scorer, $variant, $unpack)
            }, )+
            None => Self::Other(DefaultBulkScorer::new(scorer)),
          }
        }
      }
    };
  }

  // A single source always has a concrete type. No mixed-argument fallback is needed.
  macro_rules! single_float_bulk_scorer {
    ($name:ident, $scorer:ident, $values:ident,
     $( $variant:ident: $ty:ty => $unpack:expr, )+) => {
      float_bulk_scorer!($name, [], $( $variant: DefaultBulkScorer<$scorer<$values<$ty>>>, )+);

      impl<N: NumericDocValues, M: NumericDocValues, B: BinaryDocValues, S: SortedDocValues, T: Terms, Norm: NumericDocValues, BV: ByteVectorValues, FV: FloatVectorValues>
        From<$scorer<$values<FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>>>> for $name<N, M, B, S, T, Norm, BV, FV>
      {
        fn from(mut scorer: $scorer<$values<FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>>>) -> Self {
          match &scorer.values_mut().vals {
            $( FunctionValuesEnum::$variant(_) => typed_bulk_scorer!(scorer, $variant, $unpack), )+
          }
        }
      }
    };
  }

  type VectorArgs<F, N, M, B, S, T, Norm, BV, FV> =
    VectorSimilarityValues<F, FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>>;

  // Only field and constant sources can supply a vector. Keep the original
  // scorer for other arguments so errors still occur on the first vector read.
  macro_rules! vector_bulk_scorer {
    ($name:ident, $pair:ident, $scorer:ident, $func:ident, $field:ident: $ft:ty, $constant:ident: $ct:ty) => {
      type $pair<A, B> = BulkScorerEnum4<
        DefaultBulkScorer<$scorer<VectorSimilarityValues<$func, A, B, EuclideanSimilarity>>>,
        DefaultBulkScorer<$scorer<VectorSimilarityValues<$func, A, B, DotProductSimilarity>>>,
        DefaultBulkScorer<$scorer<VectorSimilarityValues<$func, A, B, CosineSimilarity>>>,
        DefaultBulkScorer<$scorer<VectorSimilarityValues<$func, A, B, MaximumInnerProductSimilarity>>>,
      >;
      float_bulk_scorer!($name, [],
        FieldField: $pair<$ft, $ft>,
        FieldConst: $pair<$ft, $ct>,
        ConstField: $pair<$ct, $ft>,
        ConstConst: $pair<$ct, $ct>,
        Other: DefaultBulkScorer<$scorer<VectorArgs<$func, N, M, B, S, T, Norm, BV, FV>>>,
      );

      impl<N: NumericDocValues, M: NumericDocValues, B: BinaryDocValues, S: SortedDocValues, T: Terms, Norm: NumericDocValues, BV: ByteVectorValues, FV: FloatVectorValues>
        From<$scorer<VectorArgs<$func, N, M, B, S, T, Norm, BV, FV>>>
        for $name<N, M, B, S, T, Norm, BV, FV>
      {
        fn from(mut scorer: $scorer<VectorArgs<$func, N, M, B, S, T, Norm, BV, FV>>) -> Self {
          use FunctionValuesEnum::{$field as Field, $constant as Const};
          let v = scorer.values_mut();
          match (&v.vector1_vals, &v.vector2_vals) {
            (Field(_), Field(_)) => Self::FieldField(vector_pair!(scorer, (Field(a), Field(b)) => (*a, *b))),
            (Field(_), Const(_)) => Self::FieldConst(vector_pair!(scorer, (Field(a), Const(b)) => (*a, b))),
            (Const(_), Field(_)) => Self::ConstField(vector_pair!(scorer, (Const(a), Field(b)) => (a, *b))),
            (Const(_), Const(_)) => Self::ConstConst(vector_pair!(scorer, (Const(a), Const(b)) => (a, b))),
            _ => Self::Other(DefaultBulkScorer::new(scorer)),
          }
        }
      }
    };
  }

  // Move the already-open values in their original order. Both matches are
  // outside the document loop, just like the dispatch for DualFloatValues.
  macro_rules! vector_pair {
    ($scorer:ident, $pattern:pat => ($first:expr, $second:expr)) => {{
      macro_rules! bind {
        ($policy:expr) => {
          DefaultBulkScorer::new($scorer.map_values(|v| {
            let $pattern = (v.vector1_vals, v.vector2_vals) else {
              unreachable!()
            };
            VectorSimilarityValues {
              vector1_vals: $first,
              vector2_vals: $second,
              similarity: $policy,
              source: v.source,
            }
          }))
        };
      }
      match $scorer.values_mut().similarity {
        Similarity::Euclidean => BulkScorerEnum4::A(bind!(EuclideanSimilarity)),
        Similarity::DotProduct => BulkScorerEnum4::B(bind!(DotProductSimilarity)),
        Similarity::Cosine => BulkScorerEnum4::C(bind!(CosineSimilarity)),
        Similarity::MaximumInnerProduct => BulkScorerEnum4::D(bind!(MaximumInnerProductSimilarity)),
      }
    }};
  }

  vector_bulk_scorer!(ByteVectorBulkScorer, ByteVectorPair, AllScorer, ByteVectorSimilarityFunction,
    ByteKnnVectorField: VectorFieldFunction<ByteKnnVectorFieldSource, BV>,
    ConstKnnByteVector: ConstKnnByteVectorValueSource);
  vector_bulk_scorer!(ByteVectorRangeBulkScorer, ByteVectorRangePair, RangeScorer, ByteVectorSimilarityFunction,
    ByteKnnVectorField: VectorFieldFunction<ByteKnnVectorFieldSource, BV>,
    ConstKnnByteVector: ConstKnnByteVectorValueSource);
  vector_bulk_scorer!(FloatVectorBulkScorer, FloatVectorPair, AllScorer, FloatVectorSimilarityFunction,
    FloatKnnVectorField: VectorFieldFunction<FloatKnnVectorFieldSource, FV>,
    ConstKnnFloat: ConstKnnFloatValueSource);
  vector_bulk_scorer!(FloatVectorRangeBulkScorer, FloatVectorRangePair, RangeScorer, FloatVectorSimilarityFunction,
    FloatKnnVectorField: VectorFieldFunction<FloatKnnVectorFieldSource, FV>,
    ConstKnnFloat: ConstKnnFloatValueSource);

  macro_rules! define_float_bulk_scorers {
    (
      inline { $( $inline:ident: $inline_ty:ty => $inline_range:ident, )* }
      boxed { $( $field:ident: $field_ty:ty => $field_range:ident, )* }
    ) => {
      define_float_bulk_scorers! {
        $( $inline: $inline_ty => std::convert::identity, )*
        $( $field: $field_ty => |v: Box<_>| *v, )*
      }
    };
    ($($values:tt)*) => {
      multi_float_bulk_scorer!(MultiFloatBulkScorer, AllScorer, MultiFloatFunction, MultiFloatValues, $($values)*);
      multi_float_bulk_scorer!(MultiFloatRangeBulkScorer, RangeScorer, MultiFloatFunction, MultiFloatValues, $($values)*);
      multi_float_bulk_scorer!(DualFloatBulkScorer, AllScorer, DualFloatFunction, DualFloatValues, $($values)*);
      multi_float_bulk_scorer!(DualFloatRangeBulkScorer, RangeScorer, DualFloatFunction, DualFloatValues, $($values)*);
      multi_float_bulk_scorer!(RangeMapFloatBulkScorer, AllScorer, RangeMapFloatValues, $($values)*);
      multi_float_bulk_scorer!(RangeMapFloatRangeBulkScorer, RangeScorer, RangeMapFloatValues, $($values)*);
      multi_float_bulk_scorer!(IfBulkScorer, AllScorer, IfValues, $($values)*);
      multi_float_bulk_scorer!(IfRangeBulkScorer, RangeScorer, IfValues, $($values)*);
      multi_float_bulk_scorer!(DefBulkScorer, AllScorer, DefValues, $($values)*);
      multi_float_bulk_scorer!(DefRangeBulkScorer, RangeScorer, DefValues, $($values)*);
      single_float_bulk_scorer!(LinearFloatBulkScorer, AllScorer, LinearFloatValues, $($values)*);
      single_float_bulk_scorer!(LinearFloatRangeBulkScorer, RangeScorer, LinearFloatValues, $($values)*);
      single_float_bulk_scorer!(ReciprocalFloatBulkScorer, AllScorer, ReciprocalFloatValues, $($values)*);
      single_float_bulk_scorer!(ScaleFloatBulkScorer, AllScorer, ScaleFloatValues, $($values)*);
      single_float_bulk_scorer!(ReciprocalFloatRangeBulkScorer, RangeScorer, ReciprocalFloatValues, $($values)*);
      single_float_bulk_scorer!(ScaleFloatRangeBulkScorer, RangeScorer, ScaleFloatValues, $($values)*);
    };
  }

  function_value_types!(define_float_bulk_scorers, FunctionValuesEnum<N, M, B, S, T, Norm, BV, FV>);
}
