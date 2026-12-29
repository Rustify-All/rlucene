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
use crate::core::document::field::Store;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::sorted_set_doc_values_field::SortedSetDocValuesField;
use crate::core::document::text_field::TextField;
use crate::core::index::BytesRef;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::{IRCLeafReader, IRCNDV, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::term::Term;
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, EmptyDISI,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::field_exists_query::{FieldExistsQuery, FieldExistsWeight};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::query::{Query, QueryBase, QueryRef, QueryWeightSsScorer};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::simple_collector::SimpleCollector;
use crate::core::search::term_query::TermQuery;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fixed_bit_set::FixedBitSet;
use crate::core::util::io_utils::IOUtils;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet;
use crate::join::{JoinUtil, ScoreMode as JoinScoreMode};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy,
  new_searcher_with_reader, random,
};
use rand::prelude::IndexedRandom;
use rand::{Rng, RngExt};
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestJoinUtil;

#[test]
fn test_simple() -> Result<()> {
  let mut random = random();
  let id_field = "id";
  let to_field = "productId";

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name1", Store::No)?);
  doc.add(TextField::from_string(id_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 1
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "2", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("2"),
  ));
  doc.add(TextField::from_string(to_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 2
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "3", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("3"),
  ));
  doc.add(TextField::from_string(to_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 3
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "more random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name2", Store::No)?);
  doc.add(TextField::from_string(id_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;
  w.commit(&mut random)?;

  // 4
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "5", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("5"),
  ));
  doc.add(TextField::from_string(to_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;

  // 5
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "6", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("6"),
  ));
  doc.add(TextField::from_string(to_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(&mut random)?)?;
  w.close(&mut random)?;

  // Search for product
  let join_query = JoinUtil::create_join_query(
    id_field,
    false,
    to_field,
    TermQuery::new(Term::from_text("name", "name2")),
    &index_searcher,
    JoinScoreMode::None,
  )?;

  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(4, result.score_docs[0].doc);
  assert_eq!(5, result.score_docs[1].doc);

  let join_query = JoinUtil::create_join_query(
    id_field,
    false,
    to_field,
    TermQuery::new(Term::from_text("name", "name1")),
    &index_searcher,
    JoinScoreMode::None,
  )?;
  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(1, result.score_docs[0].doc);
  assert_eq!(2, result.score_docs[1].doc);

  // Search for offer
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("id", "5")),
    &index_searcher,
    JoinScoreMode::None,
  )?;
  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(1, result.total_hits.value());
  assert_eq!(3, result.score_docs[0].doc);

  index_searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
#[ignore = "requires JoinUtil.createJoinQuery with an OrdinalMap"]
fn test_simple_ordinals_join() {}

#[test]
#[ignore = "requires JoinUtil.createJoinQuery with an OrdinalMap"]
fn test_ordinals_join_explain_no_matches() {}

#[test]
#[ignore = "requires JoinUtil.createJoinQuery with an OrdinalMap"]
fn test_random_ordinals_join() {}

#[test]
#[ignore = "requires JoinUtil.createJoinQuery with an OrdinalMap"]
fn test_min_max_score() {}

// FunctionQuery would be helpful, but join module doesn't depend on queries module.
pub(crate) fn numeric_doc_values_score_query(field: &str) -> Query {
  NumericDocValuesScoreQuery {
    field_query: FieldExistsQuery::new(field),
    id: Identity::new(),
  }
  .into()
}

#[derive(Clone, Debug)]
pub struct NumericDocValuesScoreQuery {
  field_query: FieldExistsQuery,
  id: Identity,
}

impl QueryBase for NumericDocValuesScoreQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = NumericDocValuesScoreWeight;

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let field_weight =
      self
        .field_query
        .clone()
        .create_weight(searcher, &ScoreMode::CompleteNoScores, boost)?;
    Ok(NumericDocValuesScoreWeight {
      query: self,
      field_weight,
    })
  }

  fn visit<QV: QueryVisitor>(&self, _visitor: &mut QV) -> Result<()> {
    Ok(())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    self.field_query.to_string(field)
  }
}

impl PartialEq for NumericDocValuesScoreQuery {
  fn eq(&self, other: &Self) -> bool {
    self.id == other.id
  }
}

impl Eq for NumericDocValuesScoreQuery {}

impl Hash for NumericDocValuesScoreQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.id.hash(state);
  }
}

impl HasIdentity for NumericDocValuesScoreQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for NumericDocValuesScoreQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

pub struct NumericDocValuesScoreWeight {
  query: NumericDocValuesScoreQuery,
  field_weight: FieldExistsWeight,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM>
  for NumericDocValuesScoreWeight
{
  fn explain(
    &self,
    _context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _doc: i32,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation> {
    // The fixture returns null in Java. Weight requires a non-null Explanation.
    Err(LuceneError::unsupported_operation(
      "No explanation for this test query",
    ))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }

  type ScorerSupplier =
    DefaultScorerSupplier<NumericDocValuesScoreScorer<QueryWeightSsScorer<IRC, SIM>, IRCNDV<IRC>>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let Some(field_scorer) = self.field_weight.scorer(context, searcher)? else {
      return Ok(None);
    };
    let price = context
      .reader()
      .get_numeric_doc_values(self.query.field_query.get_field())?
      .ok_or_else(|| LuceneError::illegal_state("Expected numeric doc values"))?;
    let scorer = NumericDocValuesScoreScorer {
      inner: field_scorer,
      price,
    };
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for NumericDocValuesScoreWeight {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

pub struct NumericDocValuesScoreScorer<S, N> {
  inner: S,
  price: N,
}

impl<S: Scorer, N: NumericDocValues> Scorable for NumericDocValuesScoreScorer<S, N> {
  type Child<'a>
    = DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    assert_eq!(
      self.inner.scoring_doc_id()?,
      self.price.advance(self.inner.scoring_doc_id()?)?
    );
    Ok(self.price.long_value()? as f32)
  }

  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(self)
  }
}

impl<S, N> FixedScore for NumericDocValuesScoreScorer<S, N> {}

impl<S: Scorer, N: NumericDocValues> Scorer for NumericDocValuesScoreScorer<S, N> {
  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(f32::INFINITY)
  }

  fn scoring_doc_id(&mut self) -> Result<i32> {
    self.inner.scoring_doc_id()
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    self.inner.has_two_phase_iterator()
  }
}

impl<S: DocIdSetIterator, N> DocIdSetIterator for NumericDocValuesScoreScorer<S, N> {
  fn doc_id(&self) -> i32 {
    self.inner.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.inner.next_doc()
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.inner.advance(target)
  }

  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.slow_advance(target)
  }

  fn cost(&self) -> Result<i64> {
    self.inner.cost()
  }
}

impl<S: DocIdSetIterator, N> DocIdSetIteratorExtensions for NumericDocValuesScoreScorer<S, N> {
  fn or_into_bit_set(&mut self, up_to: i32, words: &mut [u64]) -> Result<Option<i32>> {
    self.inner.or_into_bit_set(up_to, words)
  }

  fn get_fixed_bit_set(&self) -> Option<&FixedBitSet> {
    self.inner.get_fixed_bit_set()
  }

  fn get_sparse_fixed_bit_set(&self) -> Option<&SparseFixedBitSet> {
    self.inner.get_sparse_fixed_bit_set()
  }

  fn get_doc_base_fixed_bit_set(&self) -> Option<(usize, &FixedBitSet)> {
    self.inner.get_doc_base_fixed_bit_set()
  }
}

impl<S: DocIdSetIterator, N> BitSetIteratorAccess for NumericDocValuesScoreScorer<S, N> {
  fn is_bit_iter(&self) -> bool {
    self.inner.is_bit_iter()
  }

  fn get(&self, index: usize) -> Result<bool> {
    self.inner.get(index)
  }

  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.set_doc_id(doc)
  }

  fn bit_set_length(&self) -> Result<usize> {
    self.inner.bit_set_length()
  }
}

impl<S: TwoPhaseIterator, N> ApproximationDISI for NumericDocValuesScoreScorer<S, N> {
  fn approx_doc_id(&self) -> i32 {
    self.inner.approx_doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.inner.approx_next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.inner.approx_slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.inner.approx_cost()
  }
}

impl<S: TwoPhaseIterator, N> ApproximationBitSetAccess for NumericDocValuesScoreScorer<S, N> {
  fn approx_is_bit_iter(&self) -> bool {
    self.inner.approx_is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.inner.approx_get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.inner.approx_set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.inner.approx_bit_set_length()
  }
}

impl<S: TwoPhaseIterator, N> TwoPhaseIterator for NumericDocValuesScoreScorer<S, N> {
  fn matches(&mut self) -> Result<bool> {
    self.inner.matches()
  }

  fn match_cost(&self) -> f32 {
    self.inner.match_cost()
  }
}

#[test]
#[ignore = "requires JoinUtil.createJoinQuery with an OrdinalMap and min/max bounds"]
fn test_min_max_docs() {}

#[test]
#[ignore = "requires GlobalOrdinalsQuery and JoinUtil.createJoinQuery with an OrdinalMap"]
fn test_rewrite() {}

// TermsWithScoreCollector.MV.Avg forgets to grow beyond
// TermsWithScoreCollector.INITIAL_ARRAY_SIZE
#[test]
fn test_overflow_terms_with_score_collector() -> Result<()> {
  test_300spartans(&mut random(), true, JoinScoreMode::Avg)
}

#[test]
fn test_overflow_terms_with_score_collector_random() -> Result<()> {
  let mut random = random();
  let multiple_values = random.random();
  let score_mode = JoinScoreMode::values()[random.random_range(0..JoinScoreMode::values().len())];
  test_300spartans(&mut random, multiple_values, score_mode)
}

fn test_300spartans<R: Rng + ?Sized>(
  random: &mut R,
  multiple_values: bool,
  score_mode: JoinScoreMode,
) -> Result<()> {
  let id_field = "id";
  let to_field = "productId";

  let dir = new_directory_shared(random)?;
  let analyzer = MockAnalyzer::new(random);
  let mut iwc = new_index_writer_config_with_analyzer(random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(random)?);
  let w = RandomIndexWriter::with_config(random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name1", Store::No)?);
  doc.add(TextField::from_string(id_field, "0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("0"),
  ));
  w.add_document(random, doc)?;

  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);

  if multiple_values {
    for i in 0..300 {
      doc.add(SortedSetDocValuesField::new(
        to_field,
        BytesRef::from_string(&i.to_string()),
      ));
    }
  } else {
    doc.add(SortedDocValuesField::new(
      to_field,
      BytesRef::from_string("0"),
    ));
  }
  w.add_document(random, doc)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(random)?)?;
  w.close(random)?;

  // Search for product
  let join_query = JoinUtil::create_join_query(
    to_field,
    multiple_values,
    id_field,
    TermQuery::new(Term::from_text("price", "10.0")),
    &index_searcher,
    score_mode,
  )?;

  let result = index_searcher.search(join_query, 10)?;
  assert_eq!(1, result.total_hits.value());
  assert_eq!(0, result.score_docs[0].doc);

  index_searcher.get_index_reader().close()?;
  dir.close()
}

/// LUCENE-5487: verify a join query inside a SHOULD BQ will still use the join query's optimized
/// BulkScorers
#[test]
fn test_inside_boolean_query() -> Result<()> {
  let mut random = random();
  let id_field = "id";
  let to_field = "productId";

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name1", Store::No)?);
  doc.add(TextField::from_string(id_field, "7", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("7"),
  ));
  w.add_document(&mut random, doc)?;

  // 1
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "2", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("2"),
  ));
  doc.add(TextField::from_string(to_field, "7", Store::No)?);
  w.add_document(&mut random, doc)?;

  // 2
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "3", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("3"),
  ));
  doc.add(TextField::from_string(to_field, "7", Store::No)?);
  w.add_document(&mut random, doc)?;

  // 3
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "more random text",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "name2", Store::No)?);
  doc.add(TextField::from_string(id_field, "0", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("0"),
  ));
  w.add_document(&mut random, doc)?;
  w.commit(&mut random)?;

  // 4
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "10.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "5", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("5"),
  ));
  doc.add(TextField::from_string(to_field, "0", Store::No)?);
  w.add_document(&mut random, doc)?;

  // 5
  let mut doc = Document::new();
  doc.add(TextField::from_string("price", "20.0", Store::No)?);
  doc.add(TextField::from_string(id_field, "6", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("6"),
  ));
  doc.add(TextField::from_string(to_field, "0", Store::No)?);
  w.add_document(&mut random, doc)?;

  w.force_merge(&mut random, 1)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(&mut random)?)?;
  w.close(&mut random)?;

  // Search for product
  let join_query = JoinUtil::create_join_query(
    id_field,
    false,
    to_field,
    TermQuery::new(Term::from_text("description", "random")),
    &index_searcher,
    JoinScoreMode::Avg,
  )?;

  let mut bq = Builder::new();
  bq.add(join_query, Occur::Should)?;
  bq.add(TermQuery::new(Term::from_text("id", "3")), Occur::Should)?;

  struct SimpleCollectorImpl {
    saw_five: bool,
  }

  impl LeafCollector for SimpleCollectorImpl {
    type CompetitiveIterator<'a>
      = EmptyDISI
    where
      Self: 'a;

    fn collect<SC: Scorable + ?Sized>(&mut self, doc_id: i32, _scorer: &mut SC) -> Result<()> {
      // Hairy / evil (depends on how BooleanScorer
      // stores temporarily collected docIDs by
      // appending to head of linked list):
      if doc_id == 5 {
        self.saw_five = true;
      } else if doc_id == 1 {
        assert!(
          !self.saw_five,
          "optimized bulkScorer was not used for join query embedded in boolean query!"
        );
      }
      Ok(())
    }
  }

  impl Collector for SimpleCollectorImpl {
    type LeafCollector<'a, IRC>
      = &'a mut Self
    where
      Self: 'a,
      IRC: IndexReaderContext + 'a;

    fn get_leaf_collector<'a, W, IRC, SIM>(
      &'a mut self,
      context: &LeafReaderContext<IRCLeafReader<IRC>>,
      _weight: Option<&W>,
      _searcher: &IndexSearcher<IRC, SIM>,
    ) -> Result<Self::LeafCollector<'a, IRC>>
    where
      SIM: Similarity,
      IRC: IndexReaderContext,
      W: Weight<IRC, SIM> + ?Sized,
      IndexSearcher<IRC, SIM>: Sync,
    {
      SimpleCollector::do_set_next_reader(self, context)?;
      Ok(self)
    }

    fn score_mode(&self) -> ScoreMode {
      ScoreMode::CompleteNoScores
    }
  }

  impl SimpleCollector for SimpleCollectorImpl {}

  impl Display for SimpleCollectorImpl {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
      f.write_str(std::any::type_name::<Self>())
    }
  }

  index_searcher.search_with_collector(bq.build(), &mut SimpleCollectorImpl { saw_five: false })?;

  index_searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_simple_with_scoring() -> Result<()> {
  let mut random = random();
  let id_field = "id";
  let to_field = "movieId";

  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  // 0
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "A random movie",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "Movie 1", Store::No)?);
  doc.add(TextField::from_string(id_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 1
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "subtitle",
    "The first subtitle of this movie",
    Store::No,
  )?);
  doc.add(TextField::from_string(id_field, "2", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("2"),
  ));
  doc.add(TextField::from_string(to_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 2
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "subtitle",
    "random subtitle; random event movie",
    Store::No,
  )?);
  doc.add(TextField::from_string(id_field, "3", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("3"),
  ));
  doc.add(TextField::from_string(to_field, "1", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("1"),
  ));
  w.add_document(&mut random, doc)?;

  // 3
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "description",
    "A second random movie",
    Store::No,
  )?);
  doc.add(TextField::from_string("name", "Movie 2", Store::No)?);
  doc.add(TextField::from_string(id_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;
  w.commit(&mut random)?;

  // 4
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "subtitle",
    "a very random event happened during christmas night",
    Store::No,
  )?);
  doc.add(TextField::from_string(id_field, "5", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("5"),
  ));
  doc.add(TextField::from_string(to_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;

  // 5
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "subtitle",
    "movie end movie test 123 test 123 random",
    Store::No,
  )?);
  doc.add(TextField::from_string(id_field, "6", Store::No)?);
  doc.add(SortedDocValuesField::new(
    id_field,
    BytesRef::from_string("6"),
  ));
  doc.add(TextField::from_string(to_field, "4", Store::No)?);
  doc.add(SortedDocValuesField::new(
    to_field,
    BytesRef::from_string("4"),
  ));
  w.add_document(&mut random, doc)?;

  let index_searcher = new_searcher_with_reader(w.get_reader(&mut random)?)?;
  w.close(&mut random)?;

  // Search for movie via subtitle
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("subtitle", "random")),
    &index_searcher,
    JoinScoreMode::Max,
  )?;
  let result = index_searcher.search(join_query.clone(), 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(0, result.score_docs[0].doc);
  assert_eq!(3, result.score_docs[1].doc);
  check_boost(join_query, &index_searcher)?;

  // Score mode max.
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("subtitle", "movie")),
    &index_searcher,
    JoinScoreMode::Max,
  )?;
  let result = index_searcher.search(join_query.clone(), 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(3, result.score_docs[0].doc);
  assert_eq!(0, result.score_docs[1].doc);
  check_boost(join_query, &index_searcher)?;

  // Score mode total
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("subtitle", "movie")),
    &index_searcher,
    JoinScoreMode::Total,
  )?;
  let result = index_searcher.search(join_query.clone(), 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(0, result.score_docs[0].doc);
  assert_eq!(3, result.score_docs[1].doc);
  check_boost(join_query, &index_searcher)?;

  // Score mode avg
  let join_query = JoinUtil::create_join_query(
    to_field,
    false,
    id_field,
    TermQuery::new(Term::from_text("subtitle", "movie")),
    &index_searcher,
    JoinScoreMode::Avg,
  )?;
  let result = index_searcher.search(join_query.clone(), 10)?;
  assert_eq!(2, result.total_hits.value());
  assert_eq!(3, result.score_docs[0].doc);
  assert_eq!(0, result.score_docs[1].doc);
  check_boost(join_query, &index_searcher)?;

  index_searcher.get_index_reader().close()?;
  dir.close()
}

fn check_boost<IRC, SIM>(query: Query, searcher: &IndexSearcher<IRC, SIM>) -> Result<()>
where
  IRC: IndexReaderContext + Sync + 'static,
  SIM: Similarity,
  IndexSearcher<IRC, SIM>: Sync,
{
  let result = searcher.search(query.clone(), 10)?;
  if result.score_docs.is_empty() {
    return Ok(());
  }
  let boosted_query: Query = BoostQuery::new(query, 10.0)?.into();
  let boosted_result = searcher.search(boosted_query.clone(), 10)?;
  assert!(
    (result.score_docs[0].score * 10.0 - boosted_result.score_docs[0].score).abs() <= 0.000001
  );
  QueryUtils::check_explanations(&boosted_query, searcher)
}

#[test]
fn test_equals() -> Result<()> {
  let mut random = random();
  let num_docs = at_least(&mut random, 50);
  let dir = new_directory_shared(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let analyzer = MockAnalyzer::new(&mut random);
    let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
    let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let multi_valued = random.random();
      let join_field = if multi_valued { "mvField" } else { "svField" };
      for id in 0..num_docs {
        let mut doc = Document::new();
        doc.add(TextField::from_string("id", id.to_string(), Store::No)?);
        doc.add(TextField::from_string(
          "name",
          format!("name{}", id % 7),
          Store::No,
        )?);
        if multi_valued {
          let num_values = 1 + random.random_range(0..2);
          for _ in 0..num_values {
            doc.add(SortedSetDocValuesField::new(
              join_field,
              BytesRef::from_string(&random.random_range(0..13).to_string()),
            ));
          }
        } else {
          doc.add(SortedDocValuesField::new(
            join_field,
            BytesRef::from_string(&random.random_range(0..13).to_string()),
          ));
        }
        w.add_document(&mut random, doc)?;
      }

      let mut score_modes = JoinScoreMode::values().to_vec();
      let score_mode1 = score_modes.remove(random.random_range(0..score_modes.len()));
      let score_mode2 = *score_modes.choose(&mut random).unwrap();

      let x = {
        let r = Arc::new(w.get_reader(&mut random)?);
        let result = catch_unwind(AssertUnwindSafe(|| {
          let index_searcher = new_searcher_with_reader(r.clone())?;
          let x = JoinUtil::create_join_query(
            join_field,
            multi_valued,
            join_field,
            TermQuery::new(Term::from_text("name", "name5")),
            &index_searcher,
            score_mode1,
          )?;
          assert_eq!(
            x,
            JoinUtil::create_join_query(
              join_field,
              multi_valued,
              join_field,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "identical calls to createJoinQuery"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query(
              join_field,
              multi_valued,
              join_field,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode2,
            )?,
            "score mode ({score_mode1:?} != {score_mode2:?}), but queries are equal"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query(
              join_field,
              multi_valued,
              "other_field",
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "from fields (joinField != \"other_field\") but queries equals"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query(
              "other_field",
              multi_valued,
              join_field,
              TermQuery::new(Term::from_text("name", "name5")),
              &index_searcher,
              score_mode1,
            )?,
            "from fields (\"other_field\" != joinField) but queries equals"
          );

          assert_ne!(
            x,
            JoinUtil::create_join_query(
              "other_field",
              multi_valued,
              join_field,
              TermQuery::new(Term::from_text("name", "name6")),
              &index_searcher,
              score_mode1,
            )?,
            "fromQuery (name:name5 != name:name6) but queries equals"
          );
          Ok(x)
        }));
        IOUtils::use_or_suppress_caught_result(
          result,
          catch_unwind(AssertUnwindSafe(|| r.close())),
        )?
      };

      for i in 0..13 {
        let mut doc = Document::new();
        doc.add(TextField::from_string("id", "new_id", Store::No)?);
        doc.add(TextField::from_string("name", "name5", Store::No)?);
        if multi_valued {
          let num_values = 1 + random.random_range(0..2);
          for _ in 0..num_values {
            doc.add(SortedSetDocValuesField::new(
              join_field,
              BytesRef::from_string(&i.to_string()),
            ));
          }
        } else {
          doc.add(SortedDocValuesField::new(
            join_field,
            BytesRef::from_string(&i.to_string()),
          ));
        }
        w.add_document(&mut random, doc)?;
      }
      let r = Arc::new(w.get_reader(&mut random)?);
      let result = catch_unwind(AssertUnwindSafe(|| {
        let index_searcher = new_searcher_with_reader(r.clone())?;
        assert_ne!(
          x,
          JoinUtil::create_join_query(
            join_field,
            multi_valued,
            join_field,
            TermQuery::new(Term::from_text("name", "name5")),
            &index_searcher,
            score_mode1,
          )?,
          "Query shouldn't be equal, because different index readers "
        );
        Ok(())
      }));
      IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| r.close())))
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| w.close(&mut random))),
    )
  }));
  IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| dir.close())))
}

#[test]
#[ignore = "requires JoinUtil.createJoinQuery with an OrdinalMap"]
fn test_equals_global_ordinals_join() {}

#[test]
#[ignore = "requires the numeric JoinUtil.createJoinQuery overload"]
fn test_equals_numeric_join() {}

#[test]
#[ignore = "requires the numeric JoinUtil.createJoinQuery overload in executeRandomJoin"]
fn test_single_value_random_join() {}

// This test really takes more time, that is why the number of iterations are smaller.
#[test]
#[ignore = "requires the numeric JoinUtil.createJoinQuery overload in executeRandomJoin"]
fn test_multi_value_random_join() {}
