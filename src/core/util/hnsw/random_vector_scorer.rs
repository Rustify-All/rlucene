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
use crate::core::internal::vectorization::default_vector_util_support::DefaultVectorUtilSupport;
use crate::core::store::memory_segment_index_input::MappedFloatVectors;
use crate::core::util::bits::{Bits, BitsEnum2};
use crate::core::util::error::lucene_error::Result;

/// Scratch for a single decoded neighbor list. Only the traversal advances it.
#[derive(Default)]
pub struct NeighborBatch<'a> {
  pub(super) rows: Vec<&'a [f32]>,
  pub(super) next: usize,
  // Four independent rows share one query load per SIMD block.
  dots: [f32; 4],
}

impl NeighborBatch<'_> {
  pub(crate) fn take_dot(&mut self, query: &[f32], row: &[f32]) -> Option<f32> {
    // A hint can be skipped. Never apply a result to a different mapped row.
    if !std::ptr::eq(*self.rows.get(self.next)?, row) {
      return None;
    }
    // Compute only complete groups on demand. A short tail stays scalar
    // at the row level and uses the normal similarity implementation.
    let lane = self.next % self.dots.len();
    if lane == 0 {
      let rows = self.rows[self.next..].first_chunk()?;
      self.dots = DefaultVectorUtilSupport::dot_products(query, *rows);
    }
    self.next += 1;
    Some(self.dots[lane])
  }
}

/// A trait for scoring random nodes in batches against an abstract query.
pub trait RandomVectorScorer {
  /// Whether to scan decoded neighbors to issue [`Self::prefetch`] hints.
  /// Single-node hints during traversal do not require this extra pass.
  fn supports_neighbor_prefetch(&self) -> bool {
    false
  }

  /// Optional best-effort read hint. The default performs no provider access.
  /// Implementations must not change scores, cursor state or failure timing.
  fn prefetch(&self, _node: usize) {}

  /// Returns the score between the query and the provided node.
  ///
  /// # Arguments
  ///
  /// * `node` - a random node in the graph
  ///
  /// # Errors
  ///
  /// Returns an error if the scoring fails (e.g., I/O error).
  fn score(&self, node: usize) -> Result<f32>;

  /// Optional immutable rows and dimension for graph construction. Rows must
  /// match the ordinals used by score. Other scorers retain per-node access.
  fn buffered_float_vectors(&self) -> Option<(&[Box<[f32]>], usize)> {
    None
  }

  /// Optional concrete immutable context for fresh owning float scorers.
  fn mapped_float_vectors(&self) -> Option<MappedFloatVectors> {
    None
  }

  /// Called only for a prepared mapped context; ordinary/custom scorers retain
  /// their original score operation and error order.
  fn score_mapped_float(
    &self,
    node: usize,
    _vector: &[f32],
    _batch: &mut NeighborBatch<'_>,
  ) -> Result<f32> {
    self.score(node)
  }

  /// Returns the maximum possible ordinal for this scorer.
  fn max_ord(&self) -> usize;

  /// Translates a vector ordinal to the correct document ID.  
  /// By default, this is an identity function.
  ///
  /// # Arguments
  ///
  /// * `ord` - The vector ordinal.
  ///
  /// # Returns
  ///
  /// The document ID for the given vector ordinal.
  fn ord_to_doc(&self, ord: usize) -> Result<usize> {
    Ok(ord)
  }

  type Bits<'a, B>: Bits
  where
    B: Bits,
    Self: 'a;
  /// Returns the [`Bits`] representing live documents.  
  /// By default, this is an identity function.
  ///
  /// # Arguments
  ///
  /// * `accept_docs` - The accept docs.
  ///
  /// # Returns
  ///
  /// The accept docs.
  fn get_accept_ords<'a, B>(&'a self, accept_docs: Option<B>) -> Result<Option<Self::Bits<'a, B>>>
  where
    B: Bits;
}

macro_rules! either_random_vector_scorer {
    (
        $vis:vis $name:ident {
            bits_param = $bits_param:ident;
            bits = $bits_ty:ty;
            accept_ords = |$self_:ident, $accept_docs:ident| $accept_ords_expr:expr;
            $( $Variant:ident : $T:ident ),+ $(,)?
        }
    ) => {
        $vis enum $name<$( $T ),+> {
            $( $Variant($T), )+
        }

        impl<$( $T ),+> RandomVectorScorer for $name<$( $T ),+>
        where
            $( $T: RandomVectorScorer ),+
        {
            fn score(&self, node: usize) -> Result<f32> {
                match self {
                    $( Self::$Variant(inner) => inner.score(node), )+
                }
            }

            fn max_ord(&self) -> usize {
                match self {
                    $( Self::$Variant(inner) => inner.max_ord(), )+
                }
            }

            fn ord_to_doc(&self, ord: usize) -> Result<usize> {
                match self {
                    $( Self::$Variant(inner) => inner.ord_to_doc(ord), )+
                }
            }

            type Bits<'a, $bits_param>
                = $bits_ty
            where
                $bits_param: Bits,
                Self: 'a;

            fn get_accept_ords<'a, $bits_param>(
                &'a $self_,
                $accept_docs: Option<$bits_param>,
            ) -> Result<Option<Self::Bits<'a, $bits_param>>>
            where
                $bits_param: Bits,
            {
                $accept_ords_expr
            }
        }
    };
}

either_random_vector_scorer!(
    pub RandomVectorScorerEnum2 {
        bits_param = Q;
        bits = BitsEnum2<A::Bits<'a, Q>, B::Bits<'a, Q>>;
        accept_ords = |self, accept_docs| {
            Ok(match self {
                Self::A(inner) => inner.get_accept_ords(accept_docs)?.map(BitsEnum2::A),
                Self::B(inner) => inner.get_accept_ords(accept_docs)?.map(BitsEnum2::B),
            })
        };
        A: A,
        B: B,
    }
);
