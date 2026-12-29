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
use crate::core::document::field::Field;
use crate::core::document::field_type::FieldType;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boolean_scorer::BooleanScorer;
use crate::core::search::bulk_scorer::BulkScorer;
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set::DocIdSet;
use crate::core::search::doc_id_set_iterator::BitSetIteratorAccess;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::query::Query;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::simple_collector::SimpleCollector;
use crate::core::search::term_query::TermQuery;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::Weight;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::int_array_doc_id_set::{IntArrayDocIdSet, IntArrayDocIdSetIterator};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, is_light_mode, new_directory_shared, new_index_writer_config_with_analyzer,
  new_searcher_with_reader, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::Rng;
use rand::prelude::SliceRandom;
use std::fmt::{Display, Formatter};
use std::sync::{Arc, LazyLock};

struct TestBooleanOr {
  t1: TermQuery,
  t2: TermQuery,
  c1: TermQuery,
  c2: TermQuery,
  searcher: DefaultIndexSearchCR,
}

const FIELD_T: &str = "T";
const FIELD_C: &str = "C";

static LIGHT_CONTEXT: LazyLock<Arc<TestBooleanOr>> = LazyLock::new(|| {
  let mut random = random();
  Arc::new(build_set_up(&mut random).expect("failed to initialize TestBooleanOr"))
});

fn search<R, T>(random: &mut R, case: &TestBooleanOr, q: T) -> Result<usize>
where
  R: Rng + ?Sized,
  T: Into<Query>,
{
  let q = q.into();
  QueryUtils::check_from_searcher(random, q.clone(), &case.searcher)?;
  let v = case.searcher.search(q, 1000)?.total_hits.value();
  Ok(v)
}
#[test]
fn test_elements() -> Result<()> {
  let mut random = random();
  let case = set_up(&mut random)?;

  assert_eq!(1, search(&mut random, &case, case.t1.clone())?);
  assert_eq!(1, search(&mut random, &case, case.t2.clone())?);
  assert_eq!(1, search(&mut random, &case, case.c1.clone())?);
  assert_eq!(1, search(&mut random, &case, case.c2.clone())?);

  Ok(())
}
#[test]
/// Checks that `T:files T:deleting C:production C:optimize` finds a hit.
fn test_flat() -> Result<()> {
  let mut random = random();
  let case = set_up(&mut random)?;

  let mut q = Builder::new();
  q.add(case.t1.clone(), Occur::Should)?;
  q.add(case.t2.clone(), Occur::Should)?;
  q.add(case.c1.clone(), Occur::Should)?;
  q.add(case.c2.clone(), Occur::Should)?;
  assert_eq!(1, search(&mut random, &case, q.build())?);

  Ok(())
}

#[test]
/// Checks `(T:files T:deleting) (+C:production +C:optimize)`.
fn test_parenthesis_must() -> Result<()> {
  let mut random = random();
  let case = set_up(&mut random)?;

  let mut q3 = Builder::new();
  q3.add(case.t1.clone(), Occur::Should)?;
  q3.add(case.t2.clone(), Occur::Should)?;

  let mut q4 = Builder::new();
  q4.add(case.c1.clone(), Occur::Must)?;
  q4.add(case.c2.clone(), Occur::Must)?;

  let mut q2 = Builder::new();
  q2.add(q3.build(), Occur::Should)?;
  q2.add(q4.build(), Occur::Should)?;
  assert_eq!(1, search(&mut random, &case, q2.build())?);

  Ok(())
}

#[test]
/// Regression for a missing hit with `(T:files T:deleting) +(C:production C:optimize)`.
fn test_parenthesis_must2() -> Result<()> {
  let mut random = random();
  let case = set_up(&mut random)?;

  let mut q3 = Builder::new();
  q3.add(case.t1.clone(), Occur::Should)?;
  q3.add(case.t2.clone(), Occur::Should)?;

  let mut q4 = Builder::new();
  q4.add(case.c1.clone(), Occur::Should)?;
  q4.add(case.c2.clone(), Occur::Should)?;

  let mut q2 = Builder::new();
  q2.add(q3.build(), Occur::Should)?;
  q2.add(q4.build(), Occur::Must)?;
  assert_eq!(1, search(&mut random, &case, q2.build())?);

  Ok(())
}
#[test]
/// Regression for a missing hit with `(T:files T:deleting) (C:production C:optimize)`.
fn test_parenthesis_should() -> Result<()> {
  let mut random = random();
  let case = set_up(&mut random)?;

  let mut q3 = Builder::new();
  q3.add(case.t1.clone(), Occur::Should)?;
  q3.add(case.t2.clone(), Occur::Should)?;

  let mut q4 = Builder::new();
  q4.add(case.c1.clone(), Occur::Should)?;
  q4.add(case.c2.clone(), Occur::Should)?;

  let mut q2 = Builder::new();
  q2.add(q3.build(), Occur::Should)?;
  q2.add(q4.build(), Occur::Should)?;
  assert_eq!(1, search(&mut random, &case, q2.build())?);

  Ok(())
}
fn set_up<R>(random: &mut R) -> Result<Arc<TestBooleanOr>>
where
  R: Rng + ?Sized,
{
  if is_light_mode() {
    return Ok(LIGHT_CONTEXT.clone());
  }

  Ok(Arc::new(build_set_up(random)?))
}

fn build_set_up<R>(random: &mut R) -> Result<TestBooleanOr>
where
  R: Rng + ?Sized,
{
  let t1 = TermQuery::new(Term::from_text(FIELD_T, "files"));
  let t2 = TermQuery::new(Term::from_text(FIELD_T, "deleting"));
  let c1 = TermQuery::new(Term::from_text(FIELD_C, "production"));
  let c2 = TermQuery::new(Term::from_text(FIELD_C, "optimize"));
  let dir = new_directory_shared(random)?;
  let writer = RandomIndexWriter::new(random, dir.clone())?;

  let mut d = Document::new();
  d.add(Field::new(
    FIELD_T,
    "Optimize not deleting all files",
    FieldType::from_ref(&*crate::core::document::text_field::TYPE_STORED)?,
  ));
  d.add(Field::new(
    FIELD_C,
    "Deleted When I run an optimize in our production environment.",
    FieldType::from_ref(&*crate::core::document::text_field::TYPE_STORED)?,
  ));

  writer.add_document(random, d)?;

  let reader = writer.get_reader(random)?;
  let searcher = new_searcher_with_reader(reader)?;
  writer.close(random)?;
  Ok(TestBooleanOr {
    t1,
    t2,
    c1,
    c2,
    searcher,
  })
}
#[test]
fn test_boolean_scorer_max() -> Result<()> {
  let mut random = random();
  let _searcher = set_up(&mut random)?;
  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  let riw = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let doc_count: i32 = at_least(&mut random, 10_000);

  for _ in 0..doc_count {
    let mut doc = Document::new();
    doc.add(Field::new(
      "field",
      "a",
      FieldType::from_ref(&*crate::core::document::text_field::TYPE_NOT_STORED)?,
    ));
    riw.add_document(&mut random, doc)?;
  }

  riw.force_merge(&mut random, 1)?;
  let r = riw.get_reader(&mut random)?;
  riw.close(&mut random)?;

  let s = new_searcher_with_reader(r)?;
  let mut bq = Builder::new();
  bq.add(TermQuery::new(Term::from_text("field", "a")), Occur::Should)?;
  bq.add(TermQuery::new(Term::from_text("field", "a")), Occur::Should)?;

  let query = s.rewrite(bq.build())?;
  let w = s.create_weight(query, ScoreMode::Complete, 1.0)?;

  assert_eq!(1, s.get_top_reader_context().leaves()?.len());
  let leaf = &s.get_top_reader_context().leaves()?[0];
  let mut scorer = w.bulk_scorer(leaf, &s)?.unwrap();

  let expected_hits = doc_count as usize;
  let mut hits = FixedBitSet::new(expected_hits);
  let mut c = SimpleCollectorImpl::new(&mut hits);

  while c.end < doc_count {
    let min = c.end;
    let inc = TestUtil::next_int(&mut random, 1, 1000);
    let max = min + inc;
    c.end = max;
    scorer.score(
      &mut c,
      None::<&crate::core::util::bits::MatchAllBits>,
      min,
      max,
    )?;
  }

  assert_eq!(expected_hits, hits.cardinality());
  Ok(())
}

fn scorer(mut matches: Vec<i32>) -> Result<ScorerImpl> {
  let mut len = matches.len();
  ArrayUtil::grow_exact(&mut matches, len + 1, || 0)?;
  len = matches.len();
  matches[len - 1] = NO_MORE_DOCS;
  let it = IntArrayDocIdSet::new(matches, len - 1)?.iterator()?;
  Ok(ScorerImpl::new(it))
}

struct SimpleCollectorImpl<'a> {
  hits: &'a mut FixedBitSet,
  end: i32,
}
impl<'a> SimpleCollectorImpl<'a> {
  fn new(hits: &'a mut FixedBitSet) -> Self {
    Self { hits, end: 0 }
  }
}

impl Collector for SimpleCollectorImpl<'_> {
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

impl LeafCollector for SimpleCollectorImpl<'_> {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    assert!(doc < self.end);
    self.hits.set(doc as usize)?;
    Ok(())
  }
}

impl Display for SimpleCollectorImpl<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl SimpleCollector for SimpleCollectorImpl<'_> {}

#[test]
fn test_sub_scorer_next_is_not_match() -> Result<()> {
  let mut random = random();
  let _searcher = set_up(&mut random)?;
  // A child may return a lower bound before its actual next match. The Boolean scorer still needs
  // to find that match.
  let mut optional_scorers = vec![
    scorer(vec![100000, 1000001, 9_999_999])?,
    scorer(vec![4000, 1000051])?,
    scorer(vec![5000, 100000, 9_999_998, 9_999_999])?,
  ];
  optional_scorers.shuffle(&mut random);

  let needs_scores = rand::random::<bool>();
  let mut bs = BooleanScorer::new(optional_scorers, 1, needs_scores, 10_000_000)?;

  let matches = Vec::with_capacity(7);
  let mut collector = LeafCollectorImpl::new(matches);

  bs.score(
    &mut collector,
    None::<&crate::core::util::bits::MatchAllBits>,
    0,
    NO_MORE_DOCS,
  )?;

  let expected = [4000, 5000, 100000, 1000001, 1000051, 9_999_998, 9_999_999];
  assert_eq!(collector.matches, expected);

  Ok(())
}

struct LeafCollectorImpl {
  matches: Vec<i32>,
}
impl LeafCollectorImpl {
  fn new(matches: Vec<i32>) -> LeafCollectorImpl {
    LeafCollectorImpl { matches }
  }
}

impl Display for LeafCollectorImpl {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl LeafCollector for LeafCollectorImpl {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    self.matches.push(doc);
    Ok(())
  }
}

struct ScorerImpl {
  it: IntArrayDocIdSetIterator,
}
impl ScorerImpl {
  fn new(it: IntArrayDocIdSetIterator) -> ScorerImpl {
    Self { it }
  }
}

impl Scorable for ScorerImpl {
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    Ok(0.0)
  }

  fn cost(&self) -> Result<i64> {
    crate::core::search::doc_id_set_iterator::DocIdSetIterator::cost(&self)
  }
}

impl FixedScore for ScorerImpl {}

impl DocIdSetIterator for ScorerImpl {
  fn doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&self.it)
  }
  fn next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut self.it)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut self.it, target)
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut self.it, target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.it)
  }
}
impl crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions for ScorerImpl {
  fn get_fixed_bit_set(&self) -> Option<&crate::core::util::fixed_bit_set::FixedBitSet> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_fixed_bit_set(
      &self.it,
    )
  }
  fn get_sparse_fixed_bit_set(
    &self,
  ) -> Option<&crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_sparse_fixed_bit_set(
      &self.it,
    )
  }
  fn get_doc_base_fixed_bit_set(
    &self,
  ) -> Option<(usize, &crate::core::util::fixed_bit_set::FixedBitSet)> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_doc_base_fixed_bit_set(
      &self.it,
    )
  }
}
impl crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for ScorerImpl {
  fn is_bit_iter(&self) -> bool {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::is_bit_iter(&self.it)
  }
  fn get(&self, index: usize) -> Result<bool> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::get(&self.it, index)
  }
  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::set_doc_id(&mut self.it, doc)
  }
  fn bit_set_length(&self) -> Result<usize> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::bit_set_length(&self.it)
  }
}
impl ApproximationDISI for ScorerImpl {
  fn approx_doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&{ &self.it })
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut { &mut self.it })
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut { &mut self.it }, target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut { &mut self.it }, target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&{ &self.it })
  }
}
impl ApproximationBitSetAccess for ScorerImpl {
  fn approx_is_bit_iter(&self) -> bool {
    BitSetIteratorAccess::is_bit_iter(&{ &self.it })
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    BitSetIteratorAccess::get(&{ &self.it }, index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    BitSetIteratorAccess::set_doc_id(&mut { &mut self.it }, doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    BitSetIteratorAccess::bit_set_length(&{ &self.it })
  }
}

impl TwoPhaseIterator for ScorerImpl {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl Scorer for ScorerImpl {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.it.doc_id())
  }

  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::MAX)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    TwoPhaseState::No
  }
}
