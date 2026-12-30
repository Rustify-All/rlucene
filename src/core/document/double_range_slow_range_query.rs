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
use crate::core::document::binary_range_field_range_query::{
  BinaryRangeFieldRangeQuery, BinaryRangeFieldRangeQueryBase, BinaryRangeFieldRangeWeight,
};
use crate::core::document::double_range;
use crate::core::document::range_field_query::QueryType;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::QueryBase;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::format_java_float;
use smallvec::SmallVec;
use std::hash::{Hash, Hasher};

/// Tests `f64` ranges for intersection using binary doc values. The shared
/// query compares encoded bounds. The typed bounds are retained for
/// equality, hashing and display.
#[derive(Clone, Debug)]
pub struct DoubleRangeSlowRangeQuery {
  base: BinaryRangeFieldRangeQuery,
  limits: SmallVec<f64, 4>,
}

impl DoubleRangeSlowRangeQuery {
  pub(crate) fn new(
    field: String,
    min: &[f64],
    max: &[f64],
    query_type: QueryType,
  ) -> Result<Self> {
    let base = BinaryRangeFieldRangeQuery::new(
      field,
      encode_ranges(min, max)?,
      double_range::BYTES,
      min.len(),
      query_type,
    )?;
    let mut limits = SmallVec::with_capacity(min.len() + max.len());
    limits.extend_from_slice_copy(min);
    limits.extend_from_slice_copy(max);
    Ok(Self { base, limits })
  }

  fn min(&self) -> &[f64] {
    &self.limits[..self.base.num_dims]
  }

  fn max(&self) -> &[f64] {
    &self.limits[self.base.num_dims..]
  }
}

impl PartialEq for DoubleRangeSlowRangeQuery {
  fn eq(&self, other: &Self) -> bool {
    self.base.field == other.base.field
      && CoreHelper::array_equals_f64(self.min(), other.min())
      && CoreHelper::array_equals_f64(self.max(), other.max())
  }
}

impl Eq for DoubleRangeSlowRangeQuery {}

impl Hash for DoubleRangeSlowRangeQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.base.field.hash(state);
    for value in self.min() {
      (BitUtil::double_to_long_bits(*value) as u64).hash(state);
    }
    for value in self.max() {
      (BitUtil::double_to_long_bits(*value) as u64).hash(state);
    }
  }
}

impl BinaryRangeFieldRangeQueryBase for DoubleRangeSlowRangeQuery {
  fn binary_range_query(&self) -> &BinaryRangeFieldRangeQuery {
    &self.base
  }
}

impl HasIdentity for DoubleRangeSlowRangeQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl QueryBase for DoubleRangeSlowRangeQuery {
  type Weight<IRC, SIM>
    = BinaryRangeFieldRangeWeight<Self>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    self.base.visit(visitor, self.into())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    let mut b = String::new();
    if self.base.field.as_ref() != field {
      b.push_str(&self.base.field);
      b.push(':');
    }
    let array_to_string = |values: &[f64]| {
      values
        .iter()
        .copied()
        .map(format_java_float)
        .collect::<Vec<_>>()
        .join(", ")
    };
    b.push_str("[[");
    b.push_str(&array_to_string(self.min()));
    b.push_str("] TO [");
    b.push_str(&array_to_string(self.max()));
    b.push_str("]]");
    Ok(b)
  }

  fn create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(BinaryRangeFieldRangeQuery::create_weight(
      self, score_mode, boost,
    ))
  }
}

fn encode_ranges(min: &[f64], max: &[f64]) -> Result<Vec<u8>> {
  let mut result = vec![0u8; 2 * double_range::BYTES * min.len()];
  double_range::verify_and_encode(min, max, &mut result)?;
  Ok(result)
}

impl Accountable for DoubleRangeSlowRangeQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
