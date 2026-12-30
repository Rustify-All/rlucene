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
use crate::core::index::byte_vector_values::{ByteVectorValues, check_field};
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
use crate::core::util::error::lucene_error::Result;
use std::fmt::{self, Display};

/// Borrows a byte query vector and field name. Computes similarity for documents with a
/// vector in that field, independently of the search score. If a leaf has no vectors,
/// check the field encoding before returning no scorer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ByteVectorSimilarityValuesSource<'a> {
  field_name: &'a str,
  query_vector: &'a [u8],
}

impl<'a> ByteVectorSimilarityValuesSource<'a> {
  pub(crate) fn new(vector: &'a [u8], field_name: &'a str) -> Self {
    Self {
      field_name,
      query_vector: vector,
    }
  }
}

impl VectorSimilarityValuesSource for ByteVectorSimilarityValuesSource<'_> {
  type Scorer<LR: LeafReader> = <LR::ByteVectorValues as ByteVectorValues>::VectorScorer;

  fn get_scorer<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Scorer<LR>>> {
    let Some(vector_values) = ctx.reader().get_byte_vector_values(self.field_name)? else {
      check_field(ctx.reader(), self.field_name)?;
      return Ok(None);
    };
    vector_values.scorer(self.query_vector)
  }
}

impl DoubleValuesSource for ByteVectorSimilarityValuesSource<'_> {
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

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for ByteVectorSimilarityValuesSource<'_> {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl Display for ByteVectorSimilarityValuesSource<'_> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "ByteVectorSimilarityValuesSource(fieldName={} queryVector=[",
      self.field_name
    )?;
    for (i, &value) in self.query_vector.iter().enumerate() {
      if i != 0 {
        f.write_str(", ")?;
      }
      write!(f, "{}", value as i8)?;
    }
    f.write_str("])")
  }
}
