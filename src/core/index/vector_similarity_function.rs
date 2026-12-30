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
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::vector_util::{VECTOR_UTIL, VectorUtil};
#[cfg(test)]
use rand::{Rng, RngExt};
#[cfg(test)]
use strum::EnumCount;
use strum_macros::{Display, EnumCount, FromRepr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd, FromRepr, EnumCount, Display)]
#[repr(u8)]
/// Selects the similarity used to index vectors and rank the nearest neighbors of a query.
/// Higher scores indicate closer matches.
pub enum VectorSimilarityFunction {
  /// Scores squared Euclidean distance `d²` as `1 / (1 + d²)`.
  Euclidean,
  /// Dot product for fast cosine ranking. Normalize both indexed and query vectors first.
  /// Float vectors must have unit length and byte vectors should all have the same norm.
  /// Otherwise vector magnitude can distort the ranking. Float scores use
  /// `max((1 + dot) / 2, 0)`. Signed byte scores use `0.5 + dot / (32768 * dimension)`.
  DotProduct,
  /// Computes cosine similarity from the original vectors when their magnitudes must be
  /// preserved. For faster cosine ranking, normalize in advance and use [`Self::DotProduct`].
  /// The score is `(1 + cosine) / 2` and can be zero. The float path also clamps negative
  /// rounding errors to zero.
  Cosine,
  /// Maximum inner product preserves the effect of vector magnitude without requiring
  /// normalization. A negative dot product `x` scores `1 / (1 - x)`. Otherwise it scores
  /// `1 + x`.
  MaximumInnerProduct,
}
impl VectorSimilarityFunction {
  pub fn ordinal(&self) -> i32 {
    match self {
      VectorSimilarityFunction::Euclidean => 0,
      VectorSimilarityFunction::DotProduct => 1,
      VectorSimilarityFunction::Cosine => 2,
      VectorSimilarityFunction::MaximumInnerProduct => 3,
    }
  }
  #[cfg(test)]
  pub fn random<R: Rng + ?Sized>(rng: &mut R) -> Self {
    [
      Self::Euclidean,
      Self::DotProduct,
      Self::Cosine,
      Self::MaximumInnerProduct,
    ][rng.random_range(0..Self::COUNT)]
  }
}
/// Uses Euclidean similarity as the default, including for padding.
impl Default for VectorSimilarityFunction {
  fn default() -> Self {
    VectorSimilarityFunction::Euclidean
  }
}
/// Scoring policy selected before entering a vector scoring loop.
/// Concrete zero-sized policies preserve the same arithmetic as the metadata enum.
pub trait VectorSimilarity: Copy + Send + Sync + std::fmt::Debug {
  /// Opt in when equal float bits from immutable mapped storage are interchangeable
  /// with the original input. The default preserves the original slice for custom policies.
  const SUPPORTS_MAPPED_FLOAT_INPUT: bool = false;

  /// Optional conversion from a float dot product alone to the final score.
  const SCORE_FROM_DOT: Option<fn(f32) -> f32> = None;

  fn function(self) -> VectorSimilarityFunction;
  fn compare_f32(&self, v1: &[f32], v2: &[f32]) -> Result<f32>;
  fn compare_u8(&self, v1: &[u8], v2: &[u8]) -> Result<f32>;
}

/// Concrete `Euclidean` scoring policy.
#[derive(Clone, Copy, Debug, Default)]
pub struct EuclideanSimilarity;

impl VectorSimilarity for EuclideanSimilarity {
  const SUPPORTS_MAPPED_FLOAT_INPUT: bool = true;

  fn function(self) -> VectorSimilarityFunction {
    VectorSimilarityFunction::Euclidean
  }
  #[inline]
  fn compare_f32(&self, v1: &[f32], v2: &[f32]) -> Result<f32> {
    let distance = VECTOR_UTIL.square_distance_f32(v1, v2)?;
    Ok(1.0 / (1.0 + distance))
  }
  #[inline]
  fn compare_u8(&self, v1: &[u8], v2: &[u8]) -> Result<f32> {
    let distance = VECTOR_UTIL.square_distance_u8(v1, v2)? as f32;
    Ok(1.0 / (1.0 + distance))
  }
}

/// Concrete `DotProduct` scoring policy.
#[derive(Clone, Copy, Debug, Default)]
pub struct DotProductSimilarity;

impl DotProductSimilarity {
  fn scale(dot: f32) -> f32 {
    CoreHelper::max_f32((1.0 + dot) / 2.0, 0.0)
  }
}

impl VectorSimilarity for DotProductSimilarity {
  const SCORE_FROM_DOT: Option<fn(f32) -> f32> = Some(Self::scale);
  const SUPPORTS_MAPPED_FLOAT_INPUT: bool = true;

  fn function(self) -> VectorSimilarityFunction {
    VectorSimilarityFunction::DotProduct
  }
  #[inline]
  fn compare_f32(&self, v1: &[f32], v2: &[f32]) -> Result<f32> {
    let dot = VECTOR_UTIL.dot_product_f32(v1, v2)?;
    Ok(Self::scale(dot))
  }
  fn compare_u8(&self, v1: &[u8], v2: &[u8]) -> Result<f32> {
    VECTOR_UTIL.dot_product_score(v1, v2)
  }
}

/// Concrete `Cosine` scoring policy.
#[derive(Clone, Copy, Debug, Default)]
pub struct CosineSimilarity;

impl VectorSimilarity for CosineSimilarity {
  const SUPPORTS_MAPPED_FLOAT_INPUT: bool = true;

  fn function(self) -> VectorSimilarityFunction {
    VectorSimilarityFunction::Cosine
  }
  #[inline]
  fn compare_f32(&self, v1: &[f32], v2: &[f32]) -> Result<f32> {
    let cosine = VECTOR_UTIL.cosine_f32(v1, v2)?;
    Ok(CoreHelper::max_f32((1.0 + cosine) / 2.0, 0.0))
  }
  fn compare_u8(&self, v1: &[u8], v2: &[u8]) -> Result<f32> {
    let cosine = VECTOR_UTIL.cosine_u8(v1, v2)?;
    Ok((1.0 + cosine) / 2.0)
  }
}

/// Concrete `MaximumInnerProduct` scoring policy.
#[derive(Clone, Copy, Debug, Default)]
pub struct MaximumInnerProductSimilarity;

impl VectorSimilarity for MaximumInnerProductSimilarity {
  const SCORE_FROM_DOT: Option<fn(f32) -> f32> = Some(VectorUtil::scale_max_inner_product_score);
  const SUPPORTS_MAPPED_FLOAT_INPUT: bool = true;

  fn function(self) -> VectorSimilarityFunction {
    VectorSimilarityFunction::MaximumInnerProduct
  }
  #[inline]
  fn compare_f32(&self, v1: &[f32], v2: &[f32]) -> Result<f32> {
    let dot = VECTOR_UTIL.dot_product_f32(v1, v2)?;
    Ok(VectorUtil::scale_max_inner_product_score(dot))
  }
  fn compare_u8(&self, v1: &[u8], v2: &[u8]) -> Result<f32> {
    let dot = VECTOR_UTIL.dot_product_u8(v1, v2)? as f32;
    Ok(VectorUtil::scale_max_inner_product_score(dot))
  }
}

impl VectorSimilarityFunction {
  /// Compares vectors using the similarity recorded in field metadata.
  pub fn compare_f32(&self, v1: &[f32], v2: &[f32]) -> Result<f32> {
    match self {
      Self::Euclidean => EuclideanSimilarity.compare_f32(v1, v2),
      Self::DotProduct => DotProductSimilarity.compare_f32(v1, v2),
      Self::Cosine => CosineSimilarity.compare_f32(v1, v2),
      Self::MaximumInnerProduct => MaximumInnerProductSimilarity.compare_f32(v1, v2),
    }
  }
  /// Compares signed byte components stored as `u8` using the similarity in field metadata.
  pub fn compare_u8(&self, v1: &[u8], v2: &[u8]) -> Result<f32> {
    match self {
      Self::Euclidean => EuclideanSimilarity.compare_u8(v1, v2),
      Self::DotProduct => DotProductSimilarity.compare_u8(v1, v2),
      Self::Cosine => CosineSimilarity.compare_u8(v1, v2),
      Self::MaximumInnerProduct => MaximumInnerProductSimilarity.compare_u8(v1, v2),
    }
  }
}

impl VectorSimilarity for VectorSimilarityFunction {
  const SUPPORTS_MAPPED_FLOAT_INPUT: bool = true;

  fn function(self) -> VectorSimilarityFunction {
    self
  }
  fn compare_f32(&self, v1: &[f32], v2: &[f32]) -> Result<f32> {
    VectorSimilarityFunction::compare_f32(self, v1, v2)
  }
  fn compare_u8(&self, v1: &[u8], v2: &[u8]) -> Result<f32> {
    VectorSimilarityFunction::compare_u8(self, v1, v2)
  }
}

/// Dispatches at a field or query boundary, keeping a concrete policy inside each arm.
#[macro_export]
macro_rules! with_vector_similarity {
  ($function:expr, $similarity:ident, $body:expr) => {{
    use $crate::core::index::vector_similarity_function::*;
    match $function {
      VectorSimilarityFunction::Euclidean => {
        let $similarity = EuclideanSimilarity;
        $body
      },
      VectorSimilarityFunction::DotProduct => {
        let $similarity = DotProductSimilarity;
        $body
      },
      VectorSimilarityFunction::Cosine => {
        let $similarity = CosineSimilarity;
        $body
      },
      VectorSimilarityFunction::MaximumInnerProduct => {
        let $similarity = MaximumInnerProductSimilarity;
        $body
      },
    }
  }};
}
