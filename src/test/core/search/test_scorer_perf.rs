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
use crate::core::document::document::Document;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::collector::Collector;
use crate::core::search::collector_manager::CollectorManager;
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::constant_score_weight::ConstantScoreWeight;
use crate::core::search::explanation::Explanation;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::matches_utils::MatchWithNoTerms;
use crate::core::search::query::{Query, QueryBase, QueryWeight, QueryWeightSs};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::simple_collector::SimpleCollector;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bit_set_iterator::BitSetIterator;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
pub use crate::test_framework::core::search::query::BitSetQuery;
use crate::test_framework::core::util::lucene_test_case::{
  at_least_usize, is_night_mode, new_directory_shared, new_index_writer_config_with_analyzer,
  new_searcher_with_reader, random,
};
use rand::{Rng, RngExt};
use std::fmt::{Debug, Display, Formatter};
use std::hash::Hash;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
pub struct TestScorerPerf;

fn rand_bit_set<R>(random: &mut R, sz: usize, num_bits_to_set: usize) -> Result<FixedBitSet>
where
  R: Rng + ?Sized,
{
  let mut set = FixedBitSet::new(sz);
  for _ in 0..num_bits_to_set {
    set.set(random.random_range(0..sz))?;
  }
  Ok(set)
}

fn rand_bit_sets<R>(
  random: &mut R,
  num_sets: usize,
  set_size: usize,
) -> Result<Vec<Arc<FixedBitSet>>>
where
  R: Rng + ?Sized,
{
  let mut sets = Vec::with_capacity(num_sets);
  for _ in 0..num_sets {
    let num_bits_to_set = random.random_range(0..set_size);
    sets.push(Arc::new(rand_bit_set(random, set_size, num_bits_to_set)?));
  }
  Ok(sets)
}

fn add_clause<R>(
  random: &mut R,
  sets: &[Arc<FixedBitSet>],
  bq: &mut Builder,
  result: Option<FixedBitSet>,
  validate: bool,
) -> Result<Option<FixedBitSet>>
where
  R: Rng + ?Sized,
{
  let rnd = &sets[random.random_range(0..sets.len())];
  let q = BitSetQuery::new(rnd.clone());
  bq.add(q, Occur::Must)?;

  if validate {
    let result = if let Some(mut v) = result {
      v.and(rnd.as_ref());
      Some(v)
    } else {
      Some(rnd.as_ref().clone())
    };
    Ok(result)
  } else {
    Ok(result)
  }
}

fn do_conjunctions<R, IRC, SIM>(
  random: &mut R,
  s: &IndexSearcher<IRC, SIM>,
  sets: &[Arc<FixedBitSet>],
  iter: usize,
  max_clauses: usize,
  validate: bool,
) -> Result<()>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  R: Rng + ?Sized,
  IRC: IndexReaderContext + Sync,
  crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
{
  for _ in 0..iter {
    // Use at least two clauses so the query cannot collapse to a single term.
    let n_clauses = random.random_range(2..=max_clauses);
    let mut bq = Builder::new();
    let mut result: Option<FixedBitSet> = None;

    for _ in 0..n_clauses {
      result = add_clause(random, sets, &mut bq, result, validate)?;
    }

    let hc = s.search_with_collector_manager(bq.build(), &CountingHitCollectorManager::new())?;

    if validate {
      assert_eq!(result.unwrap().cardinality(), hc.get_count());
    }
  }
  Ok(())
}
fn do_nested_conjunctions<R, IRC, SIM>(
  random: &mut R,
  s: &IndexSearcher<IRC, SIM>,
  sets: &[Arc<FixedBitSet>],
  iter: usize,
  max_outer_clauses: usize,
  max_clauses: usize,
  validate: bool,
) -> Result<()>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  R: Rng + ?Sized,
  IRC: IndexReaderContext + Sync,
  crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
{
  let mut n_matches = 0usize;

  for _ in 0..iter {
    // Use at least two clauses at both the outer and inner levels.
    let o_clauses = random.random_range(2..=max_outer_clauses);
    let mut oq = Builder::new();
    let mut result: Option<FixedBitSet> = None;

    for _ in 0..o_clauses {
      let n_clauses = random.random_range(2..=max_clauses);
      let mut bq = Builder::new();
      for _ in 0..n_clauses {
        result = add_clause(random, sets, &mut bq, result, validate)?;
      }

      oq.add(bq.build(), Occur::Must)?;
    }

    let hc = s.search_with_collector_manager(oq.build(), &CountingHitCollectorManager::new())?;
    n_matches += hc.get_count();

    if validate {
      assert_eq!(result.unwrap().cardinality(), hc.get_count());
    }
  }
  if cfg!(feature = "test_log_verbose") {
    println!("Average number of matches={}", n_matches / iter);
  }
  Ok(())
}
#[test]
fn test_conjunctions() -> Result<()> {
  let mut random = random();
  // Exercise many small sets to expose errors at iteration boundaries.
  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  let iw = IndexWriter::new(dir.clone(), iwc)?;
  // set to false when doing performance testing
  let validate = true;

  iw.add_document(Document::new())?;
  iw.close()?;

  let r = directory_reader::open(dir)?;
  let mut s = new_searcher_with_reader(r)?;
  s.set_query_cache(None);
  let num_sets = at_least_usize(&mut random, 1000);
  let set_size = at_least_usize(&mut random, 10);
  let sets = rand_bit_sets(&mut random, num_sets, set_size)?;
  let iterations = if is_night_mode() {
    at_least_usize(&mut random, 10000)
  } else {
    at_least_usize(&mut random, 500)
  };
  let max_clauses = at_least_usize(&mut random, 5);
  do_conjunctions(&mut random, &s, &sets, iterations, max_clauses, validate)?;
  let max_outer_clauses = at_least_usize(&mut random, 3);
  let max_clauses = at_least_usize(&mut random, 3);
  do_nested_conjunctions(
    &mut random,
    &s,
    &sets,
    iterations,
    max_outer_clauses,
    max_clauses,
    validate,
  )?;

  Ok(())
}

struct CountingHitCollectorManager;
impl CountingHitCollectorManager {
  fn new() -> Self {
    Self
  }
}
impl CollectorManager for CountingHitCollectorManager {
  type C = CountingHitCollector;
  type T = CountingHitCollector;

  fn new_collector(&self) -> Result<Self::C> {
    Ok(CountingHitCollector::new())
  }

  fn reduce(&self, collectors: Vec<Self::C>) -> Result<Self::T> {
    let mut result = CountingHitCollector::new();
    collectors.into_iter().for_each(|c| {
      result.count += c.count;
      result.sum += c.sum;
    });
    Ok(result)
  }
}
struct CountingHitCollector {
  count: usize,
  sum: usize,
  doc_base: usize,
}
impl CountingHitCollector {
  fn new() -> Self {
    Self {
      count: 0,
      sum: 0,
      doc_base: 0,
    }
  }
  fn get_count(&self) -> usize {
    self.count
  }
}

impl Collector for CountingHitCollector {
  type LeafCollector<'a, IRC>
    = &'a mut Self
  where
    Self: 'a,
    IRC: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC, SIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    weight: Option<&W>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::LeafCollector<'a, IRC>>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    SimpleCollector::get_leaf_collector(self, context, weight)?;
    Ok(self)
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::CompleteNoScores
  }
}

impl LeafCollector for CountingHitCollector {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    self.count += 1;
    // Consume every global doc ID so the optimizer cannot discard the collection work.
    self.sum += doc as usize + self.doc_base;
    Ok(())
  }
}

impl Display for CountingHitCollector {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "CountingHitCollector(count={}, sum={})",
      self.count, self.sum
    )
  }
}

impl SimpleCollector for CountingHitCollector {
  fn do_set_next_reader<LR>(&mut self, context: &LeafReaderContext<LR>) -> Result<()>
  where
    LR: LeafReader,
  {
    self.doc_base = context.doc_base;
    Ok(())
  }
}
