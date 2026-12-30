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
use crate::core::index::float_vector_values::{FloatVectorValues, check_field};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::DoubleValuesSource;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::vector_similarity_values_source::{
  VectorSimilarityValues, VectorSimilarityValuesSource,
};
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};

/// Borrows a float query vector and field name. Computes similarity for documents with a
/// vector in that field, independently of the search score. If a leaf has no vectors,
/// check the field encoding before returning no scorer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FloatVectorSimilarityValuesSource<'a> {
  field_name: &'a str,
  query_vector: &'a [f32],
}

impl<'a> FloatVectorSimilarityValuesSource<'a> {
  pub(crate) fn new(vector: &'a [f32], field_name: &'a str) -> Self {
    Self {
      field_name,
      query_vector: vector,
    }
  }
}

impl VectorSimilarityValuesSource for FloatVectorSimilarityValuesSource<'_> {
  type Scorer<LR: LeafReader> = <LR::FloatVectorValues as FloatVectorValues>::VectorScorer;

  fn get_scorer<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Scorer<LR>>> {
    let Some(vector_values) = ctx.reader().get_float_vector_values(self.field_name)? else {
      check_field(ctx.reader(), self.field_name)?;
      return Ok(None);
    };
    vector_values.scorer(self.query_vector)
  }
}

impl DoubleValuesSource for FloatVectorSimilarityValuesSource<'_> {
  type Values<LR: LeafReader> =
    Option<VectorSimilarityValues<<Self as VectorSimilarityValuesSource>::Scorer<LR>>>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    VectorSimilarityValuesSource::get_values(self, ctx, scores)
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _reader: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten> {
    Ok(*self)
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for FloatVectorSimilarityValuesSource<'_> {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl Hash for FloatVectorSimilarityValuesSource<'_> {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field_name.hash(state);
    for &value in self.query_vector {
      BitUtil::float_to_int_bits(value).hash(state);
    }
  }
}

impl PartialEq for FloatVectorSimilarityValuesSource<'_> {
  fn eq(&self, other: &Self) -> bool {
    self.field_name == other.field_name
      && CoreHelper::array_equals_f32(self.query_vector, other.query_vector)
  }
}

impl Eq for FloatVectorSimilarityValuesSource<'_> {}

impl Display for FloatVectorSimilarityValuesSource<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "FloatVectorSimilarityValuesSource(fieldName={} queryVector=[",
      self.field_name
    )?;
    for (i, &value) in self.query_vector.iter().enumerate() {
      if i != 0 {
        f.write_str(", ")?;
      }
      f.write_str(&format_java_float(value))?;
    }
    f.write_str("])")
  }
}
