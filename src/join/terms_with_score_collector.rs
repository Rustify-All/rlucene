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
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set_iterator::EmptyDISI;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode as CollectorScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::Weight;
use crate::core::util::ByteBlockPool;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::bytes_ref_hash::DirectBytesRefHash;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::ScoreMode;
use crate::join::doc_values_terms_collector::{
  DocValuesTermsCollector, Function, SortedDocValuesFunction, SortedSetFunction,
  terms_leaf_collector,
};
use crate::join::generic_terms_collector::{
  CollectorVisitor, GenericTermsCollector, create_collector_mv, create_collector_sv,
};
use std::fmt::{self, Display};

const INITIAL_ARRAY_SIZE: usize = 0;

pub(super) struct TermsWithScoreCollector<F, M> {
  base: DocValuesTermsCollector<F>,
  collected_terms: DirectBytesRefHash,
  pool: ByteBlockPool,
  score_mode: M,
  score_sums: Vec<f32>,
}

// Each non-average mode is fixed before collection. Only Avg needs counts.
pub(super) trait Mode {
  const MODE: ScoreMode;
}

pub(super) struct Max;
pub(super) struct Min;
struct NoScore;
pub(super) struct Total;

impl Mode for Max {
  const MODE: ScoreMode = ScoreMode::Max;
}

impl Mode for Min {
  const MODE: ScoreMode = ScoreMode::Min;
}

impl Mode for NoScore {
  const MODE: ScoreMode = ScoreMode::None;
}

impl Mode for Total {
  const MODE: ScoreMode = ScoreMode::Total;
}

pub(super) struct Avg {
  score_counts: Vec<i32>,
}

impl<F: Function, M: Mode> TermsWithScoreCollector<F, M> {
  pub(super) fn new(doc_values_call: F, score_mode: M) -> Result<Self> {
    let base = DocValuesTermsCollector::new(doc_values_call);
    let collected_terms = DirectBytesRefHash::new()?;
    let pool = ByteBlockPool::default();
    let mut score_sums = vec![0.0; INITIAL_ARRAY_SIZE];
    if M::MODE == ScoreMode::Min {
      score_sums.fill(f32::INFINITY);
    } else if M::MODE == ScoreMode::Max {
      score_sums.fill(f32::NEG_INFINITY);
    }
    Ok(Self {
      base,
      collected_terms,
      pool,
      score_mode,
      score_sums,
    })
  }
}

impl<F, M: Mode> GenericTermsCollector for TermsWithScoreCollector<F, M>
where
  Self: Collector,
{
  type Scores = Vec<f32>;

  fn get_collected_terms(self) -> (DirectBytesRefHash, ByteBlockPool, Self::Scores) {
    (self.collected_terms, self.pool, self.score_sums)
  }

  fn get_scores_per_term(scores: Self::Scores) -> Result<Vec<f32>> {
    Ok(scores)
  }
}

// LeafCollector supplies the current Scorable directly to collect.
impl TermsWithScoreCollector<(), ()> {
  /// Collects `field` from sorted or sorted-set doc values according to its multiplicity.
  /// The score mode determines how to combine scores for each term.
  #[allow(dead_code)]
  pub(super) fn create<V: CollectorVisitor>(
    field: &str,
    multiple_values_per_document: bool,
    score_mode: ScoreMode,
    visitor: V,
  ) -> Result<V::Output> {
    if multiple_values_per_document {
      let function = DocValuesTermsCollector::sorted_set_doc_values(field);
      match score_mode {
        ScoreMode::Avg => visitor.visit(TermsWithScoreCollector::avg(function)?),
        ScoreMode::None => visitor.visit(TermsWithScoreCollector::new(function, NoScore)?),
        _ => create_collector_mv(function, score_mode, visitor),
      }
    } else {
      let function = DocValuesTermsCollector::sorted_doc_values(field);
      match score_mode {
        ScoreMode::Avg => visitor.visit(TermsWithScoreCollector::avg(function)?),
        ScoreMode::None => visitor.visit(TermsWithScoreCollector::new(function, NoScore)?),
        _ => create_collector_sv(function, score_mode, visitor),
      }
    }
  }
}

pub(super) struct TermsWithScoreLeafCollector<'a, F: Function + 'a, LR: LeafReader, M> {
  doc_values: F::Values<'a, LR>,
  collected_terms: &'a mut DirectBytesRefHash,
  pool: &'a mut ByteBlockPool,
  score_mode: &'a mut M,
  score_sums: &'a mut Vec<f32>,
}

impl<F: Function, LR: LeafReader, M> Display for TermsWithScoreLeafCollector<'_, F, LR, M> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(std::any::type_name::<TermsWithScoreCollector<F, M>>())
  }
}

// SV works with a single value per document.
impl<LR: LeafReader, M: Mode> LeafCollector
  for TermsWithScoreLeafCollector<'_, SortedDocValuesFunction<'_>, LR, M>
{
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let doc_values = &mut self.doc_values;
    let term;
    let value = if doc_values.advance_exact(doc)? {
      let ord = doc_values.ord_value()?;
      term = doc_values.lookup_ord(ord)?;
      term.as_bytes_ref()
    } else {
      BytesRef::default()
    };
    let mut ord = self.collected_terms.add(&value, self.pool)?;
    if ord < 0 {
      ord = -ord - 1;
    } else if ord as usize >= self.score_sums.len() {
      let begin = self.score_sums.len();
      let size = ArrayUtil::oversize(begin + 1, size_of::<f32>())?;
      self.score_sums.resize(size, 0.0);
      if M::MODE == ScoreMode::Min {
        self.score_sums[begin..].fill(f32::INFINITY);
      } else if M::MODE == ScoreMode::Max {
        self.score_sums[begin..].fill(f32::NEG_INFINITY);
      }
    }

    let ord = ord as usize;
    let current = scorer.score()?;
    let existing = self.score_sums[ord];
    if CoreHelper::compare_f32(existing, 0.0).is_eq() {
      self.score_sums[ord] = current;
    } else {
      match M::MODE {
        ScoreMode::Total => self.score_sums[ord] += current,
        ScoreMode::Min => {
          if current < existing {
            self.score_sums[ord] = current;
          }
        },
        ScoreMode::Max => {
          if current > existing {
            self.score_sums[ord] = current;
          }
        },
        ScoreMode::None | ScoreMode::Avg => {
          return Err(LuceneError::illegal_state(format!(
            "unexpected: {:?}",
            M::MODE
          )));
        },
      }
    }
    Ok(())
  }
}

impl<F: Function> TermsWithScoreCollector<F, Avg> {
  pub(super) fn avg(doc_values_call: F) -> Result<Self> {
    Ok(Self {
      base: DocValuesTermsCollector::new(doc_values_call),
      collected_terms: DirectBytesRefHash::new()?,
      pool: ByteBlockPool::default(),
      score_mode: Avg {
        score_counts: vec![0; INITIAL_ARRAY_SIZE],
      },
      score_sums: vec![0.0; INITIAL_ARRAY_SIZE],
    })
  }
}

// For single-valued averages, a missing value contributes to the empty term.
impl<LR: LeafReader> LeafCollector
  for TermsWithScoreLeafCollector<'_, SortedDocValuesFunction<'_>, LR, Avg>
{
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let doc_values = &mut self.doc_values;
    let term;
    let value = if doc_values.advance_exact(doc)? {
      let ord = doc_values.ord_value()?;
      term = doc_values.lookup_ord(ord)?;
      term.as_bytes_ref()
    } else {
      BytesRef::default()
    };
    let mut ord = self.collected_terms.add(&value, self.pool)?;
    if ord < 0 {
      ord = -ord - 1;
    } else if ord as usize >= self.score_sums.len() {
      let size = ArrayUtil::oversize(self.score_sums.len() + 1, size_of::<f32>())?;
      self.score_sums.resize(size, 0.0);
      self.score_mode.score_counts.resize(size, 0);
    }

    let ord = ord as usize;
    let current = scorer.score()?;
    let existing = self.score_sums[ord];
    if CoreHelper::compare_f32(existing, 0.0).is_eq() {
      self.score_sums[ord] = current;
      self.score_mode.score_counts[ord] = 1;
    } else {
      self.score_sums[ord] += current;
      self.score_mode.score_counts[ord] += 1;
    }
    Ok(())
  }
}

impl<F> GenericTermsCollector for TermsWithScoreCollector<F, Avg>
where
  Self: Collector,
{
  type Scores = (Vec<f32>, Vec<i32>);

  fn get_collected_terms(self) -> (DirectBytesRefHash, ByteBlockPool, Self::Scores) {
    (
      self.collected_terms,
      self.pool,
      (self.score_sums, self.score_mode.score_counts),
    )
  }

  fn get_scores_per_term((mut score_sums, score_counts): Self::Scores) -> Result<Vec<f32>> {
    for (sum, count) in score_sums.iter_mut().zip(score_counts) {
      *sum /= count as f32;
    }
    Ok(score_sums)
  }
}

// MV works with multiple values per document.
impl<LR: LeafReader, F: SortedSetFunction, M: Mode> LeafCollector
  for TermsWithScoreLeafCollector<'_, F, LR, M>
{
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let doc_values = &mut self.doc_values;
    if doc_values.advance_exact(doc)? {
      let mut i = 0;
      while i < doc_values.doc_value_count()? {
        let ord = doc_values.next_ord()?;
        let term = doc_values.lookup_ord(ord)?;
        let mut term_id = self.collected_terms.add(&term.as_bytes_ref(), self.pool)?;
        if term_id < 0 {
          term_id = -term_id - 1;
        } else if term_id as usize >= self.score_sums.len() {
          let begin = self.score_sums.len();
          let size = ArrayUtil::oversize(begin + 1, size_of::<f32>())?;
          self.score_sums.resize(size, 0.0);
          if M::MODE == ScoreMode::Min {
            self.score_sums[begin..].fill(f32::INFINITY);
          } else if M::MODE == ScoreMode::Max {
            self.score_sums[begin..].fill(f32::NEG_INFINITY);
          }
        }

        let term_id = term_id as usize;
        match M::MODE {
          ScoreMode::Total => self.score_sums[term_id] += scorer.score()?,
          ScoreMode::Min => {
            self.score_sums[term_id] =
              CoreHelper::min_f32(self.score_sums[term_id], scorer.score()?)
          },
          ScoreMode::Max => {
            self.score_sums[term_id] =
              CoreHelper::max_f32(self.score_sums[term_id], scorer.score()?)
          },
          ScoreMode::Avg | ScoreMode::None => {
            return Err(LuceneError::illegal_state(format!(
              "unexpected: {:?}",
              M::MODE
            )));
          },
        }
        i += 1;
      }
    }
    Ok(())
  }
}

// For multi-valued averages, count the document once for each of its terms.
impl<LR: LeafReader, F: SortedSetFunction> LeafCollector
  for TermsWithScoreLeafCollector<'_, F, LR, Avg>
{
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let doc_values = &mut self.doc_values;
    if doc_values.advance_exact(doc)? {
      let mut i = 0;
      while i < doc_values.doc_value_count()? {
        let ord = doc_values.next_ord()?;
        let term = doc_values.lookup_ord(ord)?;
        let mut term_id = self.collected_terms.add(&term.as_bytes_ref(), self.pool)?;
        if term_id < 0 {
          term_id = -term_id - 1;
        } else if term_id as usize >= self.score_sums.len() {
          let size = ArrayUtil::oversize(self.score_sums.len() + 1, size_of::<f32>())?;
          self.score_sums.resize(size, 0.0);
          self.score_mode.score_counts.resize(size, 0);
        }
        let term_id = term_id as usize;
        self.score_sums[term_id] += scorer.score()?;
        self.score_mode.score_counts[term_id] += 1;
        i += 1;
      }
    }
    Ok(())
  }
}

impl<F, M> TermsWithScoreCollector<F, M> {
  fn score_mode(&self) -> CollectorScoreMode {
    CollectorScoreMode::Complete
  }
}

impl<'f, M: Mode> Collector for TermsWithScoreCollector<SortedDocValuesFunction<'f>, M> {
  terms_leaf_collector!(
    TermsWithScoreLeafCollector<SortedDocValuesFunction<'f>, M>,
    TermsWithScoreCollector::score_mode,
    collected_terms,
    pool,
    score_mode,
    score_sums,
  );
}

impl<'f> Collector for TermsWithScoreCollector<SortedDocValuesFunction<'f>, Avg> {
  terms_leaf_collector!(
    TermsWithScoreLeafCollector<SortedDocValuesFunction<'f>, Avg>,
    TermsWithScoreCollector::score_mode,
    collected_terms,
    pool,
    score_mode,
    score_sums,
  );
}

impl<F: SortedSetFunction, M: Mode> Collector for TermsWithScoreCollector<F, M> {
  terms_leaf_collector!(
    TermsWithScoreLeafCollector<F, M>,
    TermsWithScoreCollector::score_mode,
    collected_terms, pool, score_mode, score_sums,
  );
}

impl<F: SortedSetFunction> Collector for TermsWithScoreCollector<F, Avg> {
  terms_leaf_collector!(
    TermsWithScoreLeafCollector<F, Avg>,
    TermsWithScoreCollector::score_mode,
    collected_terms, pool, score_mode, score_sums,
  );
}
