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
use crate::core::index::doc_values::EmptySorted;
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::sorted_set_doc_values_terms_enum::SortedSetDocValuesTermsEnum;
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions,
};
use crate::core::util::ByteBlockPool;
use crate::core::util::bytes_ref_hash::DirectBytesRefHash;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::ScoreMode;
use crate::join::doc_values_terms_collector::{
  Function, SortedDocValuesFunction, SortedSetFunction,
};
use crate::join::terms_collector::TermsCollector;
use crate::join::terms_with_score_collector::{Max, Min, TermsWithScoreCollector, Total};
use std::io::Write;

pub(super) trait GenericTermsCollector: Collector {
  type Scores;

  // Move the hash and its backing pool together, keeping the scores in insertion order.
  fn get_collected_terms(self) -> (DirectBytesRefHash, ByteBlockPool, Self::Scores);

  fn get_scores_per_term(scores: Self::Scores) -> Result<Vec<f32>>;
}

// Pass the concrete collector to the caller before entering the search loop.
pub(super) trait CollectorVisitor {
  type Output;
  fn visit<C: GenericTermsCollector>(self, collector: C) -> Result<Self::Output>;
}

pub(super) fn create_collector_mv<F: SortedSetFunction, V: CollectorVisitor>(
  mv_function: F,
  mode: ScoreMode,
  visitor: V,
) -> Result<V::Output> {
  match mode {
    ScoreMode::None => wrap(TermsCollector::mv(mv_function)?, visitor),
    ScoreMode::Avg => visitor.visit(TermsWithScoreCollector::avg(mv_function)?),
    ScoreMode::Max => visitor.visit(TermsWithScoreCollector::new(mv_function, Max)?),
    ScoreMode::Min => visitor.visit(TermsWithScoreCollector::new(mv_function, Min)?),
    ScoreMode::Total => visitor.visit(TermsWithScoreCollector::new(mv_function, Total)?),
  }
}

#[allow(dead_code)]
pub(super) fn verbose<W: Write, F: SortedSetFunction>(
  out: W,
  mv_function: F,
) -> impl SortedSetFunction {
  Verbose { out, mv_function }
}

struct Verbose<W, F> {
  out: W,
  mv_function: F,
}

impl<W: Write, F: SortedSetFunction> SortedSetFunction for Verbose<W, F> {
  type SortedSet<'a, LR: LeafReader>
    = VerboseDocValues<'a, W, F::SortedSet<'a, LR>>
  where
    Self: 'a;

  fn get_sorted_set<LR: LeafReader>(&mut self, reader: &LR) -> Result<Self::SortedSet<'_, LR>> {
    let target = self.mv_function.apply(reader)?;
    Ok(VerboseDocValues {
      target,
      out: &mut self.out,
    })
  }
}

struct VerboseDocValues<'a, W, DV> {
  target: DV,
  out: &'a mut W,
}

impl<W, DV> DocIdSetIteratorExtensions for VerboseDocValues<'_, W, DV> {}
impl<W, DV> BitSetIteratorAccess for VerboseDocValues<'_, W, DV> {}

impl<W: Write, DV: SortedSetDocValues> DocIdSetIterator for VerboseDocValues<'_, W, DV> {
  fn doc_id(&self) -> i32 {
    self.target.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    let doc_id = self.target.next_doc()?;
    let _ = writeln!(self.out, "\nnextDoc doc# {doc_id}");
    Ok(doc_id)
  }

  fn advance(&mut self, dest: i32) -> Result<i32> {
    let doc_id = self.target.advance(dest)?;
    let _ = writeln!(self.out, "\nadvance({dest}) -> doc# {doc_id}");
    Ok(doc_id)
  }

  fn cost(&self) -> Result<i64> {
    self.target.cost()
  }
}

impl<W: Write, DV: SortedSetDocValues> DocValuesIterator for VerboseDocValues<'_, W, DV> {
  fn advance_exact(&mut self, dest: i32) -> Result<bool> {
    let exists = self.target.advance_exact(dest)?;
    let _ = writeln!(self.out, "\nadvanceExact({dest}) -> exists# {exists}");
    Ok(exists)
  }
}

impl<W: Write, DV: SortedSetDocValues> SortedSetDocValues for VerboseDocValues<'_, W, DV> {
  type OrdValue<'a>
    = DV::OrdValue<'a>
  where
    Self: 'a;

  fn next_ord(&mut self) -> Result<i64> {
    self.target.next_ord()
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    self.target.doc_value_count()
  }

  fn lookup_ord(&mut self, ord: i64) -> Result<Self::OrdValue<'_>> {
    let val = self.target.lookup_ord(ord)?;
    let _ = writeln!(self.out, "{val}, ");
    Ok(val)
  }

  fn get_value_count(&self) -> Result<i64> {
    self.target.get_value_count()
  }

  type TermsEnum<'a>
    = SortedSetDocValuesTermsEnum<&'a mut Self>
  where
    Self: 'a;
  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    self.default_terms_enum()
  }

  type SortedDocValues = EmptySorted;
}

pub(super) fn create_collector_sv<V: CollectorVisitor>(
  sv_function: SortedDocValuesFunction<'_>,
  mode: ScoreMode,
  visitor: V,
) -> Result<V::Output> {
  match mode {
    ScoreMode::None => wrap(TermsCollector::sv(sv_function)?, visitor),
    ScoreMode::Avg => visitor.visit(TermsWithScoreCollector::avg(sv_function)?),
    ScoreMode::Max => visitor.visit(TermsWithScoreCollector::new(sv_function, Max)?),
    ScoreMode::Min => visitor.visit(TermsWithScoreCollector::new(sv_function, Min)?),
    ScoreMode::Total => visitor.visit(TermsWithScoreCollector::new(sv_function, Total)?),
  }
}

fn wrap<F, V: CollectorVisitor>(collector: TermsCollector<F>, visitor: V) -> Result<V::Output>
where
  TermsCollector<F>: GenericTermsCollector,
{
  visitor.visit(collector)
}

impl<F> GenericTermsCollector for TermsCollector<F>
where
  Self: Collector,
{
  type Scores = ();

  fn get_collected_terms(self) -> (DirectBytesRefHash, ByteBlockPool, ()) {
    let (hash, pool) = self.get_collector_terms();
    (hash, pool, ())
  }

  fn get_scores_per_term(_scores: ()) -> Result<Vec<f32>> {
    Err(LuceneError::unsupported_operation(format!(
      "scores are not available for {}",
      std::any::type_name::<Self>()
    )))
  }
}
