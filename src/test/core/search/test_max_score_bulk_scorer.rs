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
use crate::core::document::string_field::StringField;
use crate::core::index::index_writer::IndexWriter;
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::doc_id_set_iterator::BitSetIteratorAccess;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::doc_id_set_iterator::{AllDISI, DocIdSetIterator};
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_log_merge_policy, new_searcher_with_reader,
  random,
};
use std::fmt::{Display, Formatter};

use crate::core::index::directory_reader;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::bulk_scorer::BulkScorer;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::max_score_bulk_scorer::{INNER_WINDOW_SIZE, MaxScoreBulkScorer};
use crate::core::search::query::Query;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::TwoPhaseState::No;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::term_query::TermQuery;

use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::store::directory::Directory;
use crate::core::util::HasIdentity;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use rand::Rng;
use rand::prelude::SliceRandom;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestMaxScoreBulkScorer;

fn write_documents<R, D>(random: &mut R, dir: Arc<D>) -> Result<()>
where
  R: Rng + ?Sized,
  D: Directory + 'static,
{
  let mut iwc = new_index_writer_config(random)?;
  iwc.set_merge_policy(new_log_merge_policy(random)?);

  let writer = IndexWriter::new(dir, iwc)?;

  // Each array entry starts a new inner window. The numbered entries correspond to document IDs
  // that are multiples of INNER_WINDOW_SIZE.
  let docs: [&[&str]; 6] = [
    &["A", "B"],      // 0
    &["A"],           // 1
    &[],              // 2
    &["A", "B", "C"], // 3
    &["B"],           // 4
    &["B", "C"],      // 5
  ];

  for values in docs {
    let mut doc = Document::new();
    for value in values {
      doc.add(StringField::from_string("foo", *value, Store::No)?);
    }
    writer.add_document(doc)?;

    for _i in 1..INNER_WINDOW_SIZE {
      writer.add_document(Document::new())?;
    }
  }
  writer.force_merge(1)?;
  writer.close()?;
  Ok(())
}

// These basic disjunction cases overlap the WAND scorer tests.
#[test]
fn test_basics_with_two_disjunction_clauses() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  write_documents(&mut random, dir.clone())?;

  let reader = directory_reader::open(dir)?;
  let searcher = new_searcher_with_reader(reader)?;

  let clause1: Query = BoostQuery::new(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "A"))),
    2.0,
  )?
  .into();
  let clause2: Query = ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "B"))).into();

  let context = &searcher.get_leaf_contexts()?[0];

  let w1 = searcher.create_weight(searcher.rewrite(clause1)?, ScoreMode::TopScores, 1.0)?;
  let w2 = searcher.create_weight(searcher.rewrite(clause2)?, ScoreMode::TopScores, 1.0)?;

  let scorer1 = w1
    .scorer(context, &searcher)?
    .expect("expected scorer1 to be present");
  let scorer2 = w2
    .scorer(context, &searcher)?
    .expect("expected scorer2 to be present");

  let max_doc = context.reader().max_doc()?;
  let mut bulk_scorer = MaxScoreBulkScorer::with_no_filter(max_doc, vec![scorer1, scorer2])?;

  let mut collector = LeafCollectorImpl1::new();

  bulk_scorer.score(
    &mut collector,
    None::<&crate::core::util::bits::MatchAllBits>,
    0,
    NO_MORE_DOCS,
  )?;

  Ok(())
}

#[test]
fn test_filtered_disjunction() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  write_documents(&mut random, dir.clone())?;

  let reader = directory_reader::open(dir)?;
  let searcher = new_searcher_with_reader(reader)?;

  let clause1: Query = BoostQuery::new(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "A"))),
    2.0,
  )?
  .into();

  let clause2: Query = ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "C"))).into();

  let filter: Query = TermQuery::new(Term::from_text("foo", "B")).into();

  let context = &searcher.get_leaf_contexts()?[0];

  let w1 = searcher.create_weight(searcher.rewrite(clause1)?, ScoreMode::TopScores, 1.0)?;
  let w2 = searcher.create_weight(searcher.rewrite(clause2)?, ScoreMode::TopScores, 1.0)?;
  let wf = searcher.create_weight(searcher.rewrite(filter)?, ScoreMode::TopScores, 1.0)?;

  let scorer1 = w1
    .scorer(context, &searcher)?
    .expect("expected scorer1 to be present");
  let scorer2 = w2
    .scorer(context, &searcher)?
    .expect("expected scorer2 to be present");
  let filter_scorer = wf
    .scorer(context, &searcher)?
    .expect("expected filter scorer to be present");

  let max_doc = context.reader().max_doc()?;
  let mut bulk_scorer =
    MaxScoreBulkScorer::new(max_doc, vec![scorer1, scorer2], Some(filter_scorer))?;

  let mut collector = LeafCollectorImpl2::new();

  bulk_scorer.score(
    &mut collector,
    None::<&crate::core::util::bits::MatchAllBits>,
    0,
    NO_MORE_DOCS,
  )?;

  Ok(())
}

#[test]
fn test_filtered_disjunction_with_skipping() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  write_documents(&mut random, dir.clone())?;

  let reader = directory_reader::open(dir)?;
  let searcher = new_searcher_with_reader(reader)?;

  let clause1: Query = BoostQuery::new(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "A"))),
    2.0,
  )?
  .into();

  let clause2: Query = ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "C"))).into();

  let filter: Query = TermQuery::new(Term::from_text("foo", "B")).into();

  let context = &searcher.get_leaf_contexts()?[0];

  let w1 = searcher.create_weight(searcher.rewrite(clause1)?, ScoreMode::TopScores, 1.0)?;
  let w2 = searcher.create_weight(searcher.rewrite(clause2)?, ScoreMode::TopScores, 1.0)?;
  let wf = searcher.create_weight(searcher.rewrite(filter)?, ScoreMode::TopScores, 1.0)?;

  let scorer1 = w1.scorer(context, &searcher)?.expect("expected scorer1");
  let scorer2 = w2.scorer(context, &searcher)?.expect("expected scorer2");
  let filter_scorer = wf
    .scorer(context, &searcher)?
    .expect("expected filter scorer");

  let max_doc = context.reader().max_doc()?;
  let mut bulk_scorer =
    MaxScoreBulkScorer::new(max_doc, vec![scorer1, scorer2], Some(filter_scorer))?;

  let mut collector = LeafCollectorImpl3::new();

  bulk_scorer.score(
    &mut collector,
    None::<&crate::core::util::bits::MatchAllBits>,
    0,
    NO_MORE_DOCS,
  )?;

  Ok(())
}

#[test]
fn test_basics_with_two_disjunction_clauses_and_skipping() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  write_documents(&mut random, dir.clone())?;

  let reader = directory_reader::open(dir)?;
  let searcher = new_searcher_with_reader(reader)?;

  let clause1: Query = BoostQuery::new(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "A"))),
    2.0,
  )?
  .into();

  let clause2: Query = ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "B"))).into();

  let context = &searcher.get_leaf_contexts()?[0];

  let w1 = searcher.create_weight(searcher.rewrite(clause1)?, ScoreMode::TopScores, 1.0)?;
  let w2 = searcher.create_weight(searcher.rewrite(clause2)?, ScoreMode::TopScores, 1.0)?;

  let scorer1 = w1.scorer(context, &searcher)?.expect("expected scorer1");
  let scorer2 = w2.scorer(context, &searcher)?.expect("expected scorer2");

  let max_doc = context.reader().max_doc()?;
  let mut bulk_scorer = MaxScoreBulkScorer::with_no_filter(max_doc, vec![scorer1, scorer2])?;

  let mut collector = LeafCollectorImpl4::new();

  bulk_scorer.score(
    &mut collector,
    None::<&crate::core::util::bits::MatchAllBits>,
    0,
    NO_MORE_DOCS,
  )?;

  Ok(())
}
#[test]
fn test_basics_with_three_disjunction_clauses() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  write_documents(&mut random, dir.clone())?;

  let reader = directory_reader::open(dir)?;
  let searcher = new_searcher_with_reader(reader)?;

  let clause1: Query = BoostQuery::new(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "A"))),
    2.0,
  )?
  .into();

  let clause2: Query = ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "B"))).into();

  let clause3: Query = BoostQuery::new(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "C"))),
    3.0,
  )?
  .into();

  let context = &searcher.get_leaf_contexts()?[0];

  let w1 = searcher.create_weight(searcher.rewrite(clause1)?, ScoreMode::TopScores, 1.0)?;
  let w2 = searcher.create_weight(searcher.rewrite(clause2)?, ScoreMode::TopScores, 1.0)?;
  let w3 = searcher.create_weight(searcher.rewrite(clause3)?, ScoreMode::TopScores, 1.0)?;

  let scorer1 = w1.scorer(context, &searcher)?.expect("expected scorer1");
  let scorer2 = w2.scorer(context, &searcher)?.expect("expected scorer2");
  let scorer3 = w3.scorer(context, &searcher)?.expect("expected scorer3");

  let max_doc = context.reader().max_doc()?;
  let mut bulk_scorer =
    MaxScoreBulkScorer::with_no_filter(max_doc, vec![scorer1, scorer2, scorer3])?;

  let mut collector = LeafCollectorImpl5::new();

  bulk_scorer.score(
    &mut collector,
    None::<&crate::core::util::bits::MatchAllBits>,
    0,
    NO_MORE_DOCS,
  )?;

  Ok(())
}
#[test]
fn test_basics_with_three_disjunction_clauses_and_skipping() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  write_documents(&mut random, dir.clone())?;

  let reader = directory_reader::open(dir)?;
  let searcher = new_searcher_with_reader(reader)?;

  let clause1: Query = BoostQuery::new(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "A"))),
    2.0,
  )?
  .into();

  let clause2: Query = ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "B"))).into();

  let clause3: Query = BoostQuery::new(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("foo", "C"))),
    3.0,
  )?
  .into();

  let context = &searcher.get_leaf_contexts()?[0];

  let w1 = searcher.create_weight(searcher.rewrite(clause1)?, ScoreMode::TopScores, 1.0)?;
  let w2 = searcher.create_weight(searcher.rewrite(clause2)?, ScoreMode::TopScores, 1.0)?;
  let w3 = searcher.create_weight(searcher.rewrite(clause3)?, ScoreMode::TopScores, 1.0)?;

  let scorer1 = w1.scorer(context, &searcher)?.expect("expected scorer1");
  let scorer2 = w2.scorer(context, &searcher)?.expect("expected scorer2");
  let scorer3 = w3.scorer(context, &searcher)?.expect("expected scorer3");

  let max_doc = context.reader().max_doc()?;
  let mut bulk_scorer =
    MaxScoreBulkScorer::with_no_filter(max_doc, vec![scorer1, scorer2, scorer3])?;

  let mut collector = LeafCollectorImpl6::new();

  bulk_scorer.score(
    &mut collector,
    None::<&crate::core::util::bits::MatchAllBits>,
    0,
    NO_MORE_DOCS,
  )?;

  Ok(())
}

#[test]
fn test_deletes() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = IndexWriter::new(dir.clone(), iwc)?;

  let mut doc1 = Document::new();
  doc1.add(StringField::from_string("field", "foo", Store::No)?);
  doc1.add(StringField::from_string("field", "bar", Store::No)?);
  doc1.add(StringField::from_string("field", "quux", Store::No)?);

  let mut doc2 = Document::new();
  let mut doc3 = Document::new();
  doc2.add(StringField::from_string("field", "foo", Store::No)?);
  doc2.add(StringField::from_string("field", "bar", Store::No)?);
  doc2.add(StringField::from_string("field", "quux", Store::No)?);
  doc3.add(StringField::from_string("field", "foo", Store::No)?);
  doc3.add(StringField::from_string("field", "bar", Store::No)?);
  doc3.add(StringField::from_string("field", "quux", Store::No)?);

  doc1.add(StringField::from_string("id", "1", Store::No)?);
  doc2.add(StringField::from_string("id", "2", Store::No)?);
  doc3.add(StringField::from_string("id", "3", Store::No)?);

  w.add_document(doc1)?;
  w.add_document(doc2)?;
  w.add_document(doc3)?;

  w.force_merge(1)?;

  let reader = directory_reader::open_from_writer(&w)?;
  w.close()?;

  let mut builder = Builder::new();
  builder
    .add(
      BoostQuery::new(
        ConstantScoreQuery::new(TermQuery::new(Term::from_text("field", "foo"))),
        1.0,
      )?,
      Occur::Should,
    )?
    .add(
      BoostQuery::new(
        ConstantScoreQuery::new(TermQuery::new(Term::from_text("field", "bar"))),
        1.5,
      )?,
      Occur::Should,
    )?
    .add(
      BoostQuery::new(
        ConstantScoreQuery::new(TermQuery::new(Term::from_text("field", "quux"))),
        0.1,
      )?,
      Occur::Should,
    )?;
  let query: Query = builder.build().into();

  let searcher = new_searcher_with_reader(reader)?;
  let weight = searcher.create_weight(searcher.rewrite(query)?, ScoreMode::TopScores, 1.0)?;

  let live_docs = BitsImpl::new();

  // These thresholds respectively leave three, two and one essential clauses, then make two
  // clauses required.
  for &min_competitive_score in &[0.0f32, 1.0, 1.2, 2.0] {
    let context = &searcher.get_leaf_contexts()?[0];
    let mut bulk_scorer = weight
      .bulk_scorer(context, &searcher)?
      .expect("expected bulk scorer");

    let mut collector = LeafCollectorImpl7::new(min_competitive_score);

    bulk_scorer.score(&mut collector, Some(&live_docs), 0, NO_MORE_DOCS)?;
    collector.finish()?;
  }

  Ok(())
}

#[test]
fn test_partition() -> Result<()> {
  let mut random = random();
  // Simulate collecting "the quick fox" as the minimum competitive score rises.
  let mut the = FakeScorer::new("the");
  the.cost = 9000;
  the.max_score = 0.1;
  the.doc_id = 4;
  the.max_score_up_to = 130;

  let mut quick = FakeScorer::new("quick");
  quick.cost = 1000;
  quick.max_score = 1.0;
  quick.doc_id = 4;
  quick.max_score_up_to = 999;

  let mut fox = FakeScorer::new("fox");
  fox.cost = 900;
  fox.max_score = 1.1;
  fox.doc_id = 10;
  fox.max_score_up_to = 1200;

  let scorers = vec![the, quick, fox];
  let mut scorer = MaxScoreBulkScorer::with_no_filter(10_000, scorers)?;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // Initially every clause is essential and none is required.
  assert_eq!(0, scorer.first_essential_scorer);
  assert_eq!(3, scorer.first_required_scorer);

  // Below every individual maximum score.
  scorer.scorable.min_competitive_score = 0.09;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // Each term can still meet the threshold alone, so all remain essential.
  assert_eq!(0, scorer.first_essential_scorer);
  assert_eq!(3, scorer.first_required_scorer);

  // equal to the maximum score of `the`
  scorer.scorable.min_competitive_score = 0.1;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // Equality keeps even the weakest term essential. No clause is required yet.
  assert_eq!(0, scorer.first_essential_scorer);
  assert_eq!(3, scorer.first_required_scorer);

  // Greater than the maximum score of "the".
  scorer.scorable.min_competitive_score = 0.11;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // Only "the" becomes nonessential, and no term is required.
  assert_eq!(1, scorer.first_essential_scorer);
  assert_eq!(3, scorer.first_required_scorer);
  assert_eq!(0, scorer.all_scorers_idx[0]); // the

  // equal to the sum of the max scores of the and quick
  scorer.scorable.min_competitive_score = 1.1;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // The two weaker terms together can still reach the threshold, so "fox" is optional.
  assert_eq!(1, scorer.first_essential_scorer);
  assert_eq!(3, scorer.first_required_scorer);
  assert_eq!(0, scorer.all_scorers_idx[0]); // the

  // greater than the sum of the max scores of the and quick
  scorer.scorable.min_competitive_score = 1.11;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // "the" and "quick" are nonessential. Only "fox" is essential and it must match.
  assert_eq!(2, scorer.first_essential_scorer);
  assert_eq!(2, scorer.first_required_scorer);
  assert_eq!(0, scorer.all_scorers_idx[0]); // the
  assert_eq!(1, scorer.all_scorers_idx[1]); // quick
  assert_eq!(2, scorer.all_scorers_idx[2]); // fox

  // equal to the sum of the max scores of the and fox
  scorer.scorable.min_competitive_score = 1.2;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // "the" and "fox" can still reach the threshold without "quick", leaving only "fox" required.
  assert_eq!(2, scorer.first_essential_scorer);
  assert_eq!(2, scorer.first_required_scorer);
  assert_eq!(0, scorer.all_scorers_idx[0]);
  assert_eq!(1, scorer.all_scorers_idx[1]);
  assert_eq!(2, scorer.all_scorers_idx[2]);

  // greater than the sum of the max scores of the and fox
  scorer.scorable.min_competitive_score = 1.21;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // "fox" still leads alone, but both "quick" and "fox" must now match.
  assert_eq!(2, scorer.first_essential_scorer);
  assert_eq!(1, scorer.first_required_scorer);
  assert_eq!(0, scorer.all_scorers_idx[0]);
  assert_eq!(1, scorer.all_scorers_idx[1]);
  assert_eq!(2, scorer.all_scorers_idx[2]);

  // equal to the sum of the max scores of quick and fox
  scorer.scorable.min_competitive_score = 2.1;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // "quick" and "fox" together suffice, so "the" remains optional.
  assert_eq!(2, scorer.first_essential_scorer);
  assert_eq!(1, scorer.first_required_scorer);
  assert_eq!(0, scorer.all_scorers_idx[0]);
  assert_eq!(1, scorer.all_scorers_idx[1]);
  assert_eq!(2, scorer.all_scorers_idx[2]);

  // greater than the sum of the max scores of quick and fox
  scorer.scorable.min_competitive_score = 2.11;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // Only "fox" is essential, yet all three terms must match.
  assert_eq!(2, scorer.first_essential_scorer);
  assert_eq!(0, scorer.first_required_scorer);
  assert_eq!(0, scorer.all_scorers_idx[0]);
  assert_eq!(1, scorer.all_scorers_idx[1]);
  assert_eq!(2, scorer.all_scorers_idx[2]);

  // equal to the sum of the max scores of all terms
  scorer.scorable.min_competitive_score = 2.2;
  scorer.all_scorers_idx.shuffle(&mut random);
  scorer.update_max_window_scores(4, 100)?;
  assert!(scorer.partition_scorers()?);
  // All three are still required and their combined bound is just competitive enough.
  assert_eq!(2, scorer.first_essential_scorer);
  assert_eq!(0, scorer.first_required_scorer);
  assert_eq!(0, scorer.all_scorers_idx[0]);
  assert_eq!(1, scorer.all_scorers_idx[1]);
  assert_eq!(2, scorer.all_scorers_idx[2]);

  // greater than the sum of the max scores of all terms
  scorer.scorable.min_competitive_score = 2.21;
  scorer.update_max_window_scores(4, 100)?;
  // Even the combined maximum falls short, so skip the entire window.
  assert!(!scorer.partition_scorers()?);

  Ok(())
}

struct FakeScorer {
  to_string: &'static str,
  doc_id: i32,
  max_score_up_to: i32,
  max_score: f32,
  cost: i32,
  disi: AllDISI,
}

impl Display for FakeScorer {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", self.to_string)
  }
}
impl FakeScorer {
  fn new(to_string: &'static str) -> Self {
    let cost = 10;
    // Use an all-docs iterator to expose the chosen initial iteration cost.
    let disi = AllDISI::new(cost);
    Self {
      to_string,
      doc_id: -1,
      max_score_up_to: NO_MORE_DOCS,
      max_score: 1.0,
      cost: 10,
      disi,
    }
  }
}

impl Scorable for FakeScorer {
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn cost(&self) -> Result<i64> {
    crate::core::search::doc_id_set_iterator::DocIdSetIterator::cost(&self)
  }
}

impl crate::core::search::scorable::FixedScore for FakeScorer {}

impl DocIdSetIterator for FakeScorer {
  fn doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&self.disi)
  }
  fn next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut self.disi)
  }
  fn advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut self.disi, target)
  }
  fn slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut self.disi, target)
  }
  fn cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&self.disi)
  }
}
impl crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions for FakeScorer {
  fn get_fixed_bit_set(&self) -> Option<&crate::core::util::fixed_bit_set::FixedBitSet> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_fixed_bit_set(
      &self.disi,
    )
  }
  fn get_sparse_fixed_bit_set(
    &self,
  ) -> Option<&crate::core::util::sparse_fixed_bit_set::SparseFixedBitSet> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_sparse_fixed_bit_set(
      &self.disi,
    )
  }
  fn get_doc_base_fixed_bit_set(
    &self,
  ) -> Option<(usize, &crate::core::util::fixed_bit_set::FixedBitSet)> {
    crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions::get_doc_base_fixed_bit_set(
      &self.disi,
    )
  }
}
impl crate::core::search::doc_id_set_iterator::BitSetIteratorAccess for FakeScorer {
  fn is_bit_iter(&self) -> bool {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::is_bit_iter(&self.disi)
  }
  fn get(&self, index: usize) -> Result<bool> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::get(&self.disi, index)
  }
  fn set_doc_id(&mut self, doc: i32) -> Result<()> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::set_doc_id(&mut self.disi, doc)
  }
  fn bit_set_length(&self) -> Result<usize> {
    crate::core::search::doc_id_set_iterator::BitSetIteratorAccess::bit_set_length(&self.disi)
  }
}
impl ApproximationDISI for FakeScorer {
  fn approx_doc_id(&self) -> i32 {
    DocIdSetIterator::doc_id(&{ &self.disi })
  }
  fn approx_next_doc(&mut self) -> Result<i32> {
    DocIdSetIterator::next_doc(&mut { &mut self.disi })
  }
  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::advance(&mut { &mut self.disi }, target)
  }
  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    DocIdSetIterator::slow_advance(&mut { &mut self.disi }, target)
  }
  fn approx_cost(&self) -> Result<i64> {
    DocIdSetIterator::cost(&{ &self.disi })
  }
}
impl ApproximationBitSetAccess for FakeScorer {
  fn approx_is_bit_iter(&self) -> bool {
    BitSetIteratorAccess::is_bit_iter(&{ &self.disi })
  }
  fn approx_get(&self, index: usize) -> Result<bool> {
    BitSetIteratorAccess::get(&{ &self.disi }, index)
  }
  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    BitSetIteratorAccess::set_doc_id(&mut { &mut self.disi }, doc)
  }
  fn approx_bit_set_length(&self) -> Result<usize> {
    BitSetIteratorAccess::bit_set_length(&{ &self.disi })
  }
}

impl TwoPhaseIterator for FakeScorer {
  fn matches(&mut self) -> Result<bool> {
    Ok(true)
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl Scorer for FakeScorer {
  fn scoring_doc_id(&mut self) -> Result<i32> {
    Ok(self.doc_id)
  }

  fn advance_shallow(&mut self, _target: i32) -> Result<i32> {
    Ok(self.max_score_up_to)
  }

  fn get_max_score(&mut self, _up_to: i32) -> Result<f32> {
    Ok(self.max_score)
  }

  fn has_two_phase_iterator(&self) -> TwoPhaseState {
    No
  }
}

struct LeafCollectorImpl1 {
  i: i32,
}
impl LeafCollectorImpl1 {
  fn new() -> Self {
    Self { i: 0 }
  }
}

impl Display for LeafCollectorImpl1 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl LeafCollector for LeafCollectorImpl1 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, _scorer: &mut SC) -> Result<()> {
    Ok(())
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let idx = self.i;
    self.i += 1;

    match idx {
      0 => {
        assert_eq!(0, doc);
        assert_eq!(3.0, scorer.score()?);
      },
      1 => {
        assert_eq!(4096, doc);
        assert_eq!(2.0, scorer.score()?);
      },
      2 => {
        assert_eq!(12288, doc);
        assert_eq!(3.0, scorer.score()?);
      },
      3 => {
        assert_eq!(16384, doc);
        assert_eq!(1.0, scorer.score()?);
      },
      4 => {
        assert_eq!(20480, doc);
        assert_eq!(1.0, scorer.score()?);
      },
      _ => {
        unreachable!("unexpected collect call");
      },
    }
    Ok(())
  }
}
struct LeafCollectorImpl2 {
  i: i32,
}

impl LeafCollectorImpl2 {
  fn new() -> Self {
    Self { i: 0 }
  }
}

impl Display for LeafCollectorImpl2 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl LeafCollector for LeafCollectorImpl2 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, _scorer: &mut SC) -> Result<()> {
    Ok(())
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let idx = self.i;
    self.i += 1;

    match idx {
      0 => {
        assert_eq!(0, doc);
        assert_eq!(2.0, scorer.score()?);
      },
      1 => {
        assert_eq!(12288, doc);
        assert_eq!(3.0, scorer.score()?);
      },
      2 => {
        assert_eq!(20480, doc);
        assert_eq!(1.0, scorer.score()?);
      },
      _ => {
        unreachable!("unexpected collect call");
      },
    }

    Ok(())
  }
}
struct LeafCollectorImpl3 {
  i: i32,
}

impl LeafCollectorImpl3 {
  fn new() -> Self {
    Self { i: 0 }
  }
}

impl Display for LeafCollectorImpl3 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl LeafCollector for LeafCollectorImpl3 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, _scorer: &mut SC) -> Result<()> {
    Ok(())
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let idx = self.i;
    self.i += 1;

    match idx {
      0 => {
        assert_eq!(0, doc);
        assert_eq!(2.0, scorer.score()?);
        scorer.set_min_competitive_score(2.0f32.next_up())?;
      },
      1 => {
        assert_eq!(12288, doc);
        assert_eq!(3.0, scorer.score()?);
        scorer.set_min_competitive_score(3.0f32.next_up())?;
      },
      _ => {
        println!("{}", self.i);
        unreachable!("unexpected collect call");
      },
    }

    Ok(())
  }
}
struct LeafCollectorImpl4 {
  i: i32,
}

impl LeafCollectorImpl4 {
  fn new() -> Self {
    Self { i: 0 }
  }
}

impl Display for LeafCollectorImpl4 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl LeafCollector for LeafCollectorImpl4 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, _scorer: &mut SC) -> Result<()> {
    Ok(())
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let idx = self.i;
    self.i += 1;

    match idx {
      0 => {
        assert_eq!(0, doc);
        assert_eq!(3.0, scorer.score()?);
      },
      1 => {
        assert_eq!(4096, doc);
        assert_eq!(2.0, scorer.score()?);
        // Simulate top-two collection. Later hits must beat the weaker of the two scores.
        scorer.set_min_competitive_score(2.0f32.next_up())?;
      },
      2 => {
        assert_eq!(12288, doc);
        assert_eq!(3.0, scorer.score()?);
        scorer.set_min_competitive_score(3.0f32.next_up())?;
      },
      _ => {
        unreachable!("unexpected collect call");
      },
    }

    Ok(())
  }
}
struct LeafCollectorImpl5 {
  i: i32,
}

impl LeafCollectorImpl5 {
  fn new() -> Self {
    Self { i: 0 }
  }
}

impl Display for LeafCollectorImpl5 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl LeafCollector for LeafCollectorImpl5 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, _scorer: &mut SC) -> Result<()> {
    Ok(())
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let idx = self.i;
    self.i += 1;

    match idx {
      0 => {
        assert_eq!(0, doc);
        assert_eq!(3.0, scorer.score()?);
      },
      1 => {
        assert_eq!(4096, doc);
        assert_eq!(2.0, scorer.score()?);
      },
      2 => {
        assert_eq!(12288, doc);
        assert_eq!(6.0, scorer.score()?);
      },
      3 => {
        assert_eq!(16384, doc);
        assert_eq!(1.0, scorer.score()?);
      },
      4 => {
        assert_eq!(20480, doc);
        assert_eq!(4.0, scorer.score()?);
      },
      _ => {
        unreachable!("unexpected collect call");
      },
    }

    Ok(())
  }
}
struct LeafCollectorImpl6 {
  i: i32,
}

impl LeafCollectorImpl6 {
  fn new() -> Self {
    Self { i: 0 }
  }
}

impl Display for LeafCollectorImpl6 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl LeafCollector for LeafCollectorImpl6 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, _scorer: &mut SC) -> Result<()> {
    Ok(())
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    let idx = self.i;
    self.i += 1;

    match idx {
      0 => {
        assert_eq!(0, doc);
        assert_eq!(3.0, scorer.score()?);
      },
      1 => {
        assert_eq!(4096, doc);
        assert_eq!(2.0, scorer.score()?);
        // The top two are now full. Raise the threshold just above the lower score.
        scorer.set_min_competitive_score(2.0f32.next_up())?;
      },
      2 => {
        assert_eq!(12288, doc);
        assert_eq!(6.0, scorer.score()?);
        scorer.set_min_competitive_score(3.0f32.next_up())?;
      },
      3 => {
        assert_eq!(20480, doc);
        assert_eq!(4.0, scorer.score()?);
        scorer.set_min_competitive_score(4.0f32.next_up())?;
      },
      _ => {
        unreachable!("unexpected collect call");
      },
    }

    Ok(())
  }
}
struct LeafCollectorImpl7 {
  i: i32,
  min_competitive_score: f32,
}

impl LeafCollectorImpl7 {
  fn new(min_competitive_score: f32) -> Self {
    Self {
      i: 0,
      min_competitive_score,
    }
  }
}

impl Display for LeafCollectorImpl7 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>(),)
  }
}

impl LeafCollector for LeafCollectorImpl7 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
    scorer.set_min_competitive_score(self.min_competitive_score)?;
    Ok(())
  }

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    assert_eq!(1, doc);
    assert_eq!(0, self.i);
    self.i += 1;
    Ok(())
  }

  fn finish(&mut self) -> Result<()> {
    assert_eq!(1, self.i);
    Ok(())
  }
}

struct BitsImpl {
  id: Identity,
}
impl BitsImpl {
  fn new() -> Self {
    Self {
      id: Identity::new(),
    }
  }
}

impl HasIdentity for BitsImpl {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Bits for BitsImpl {
  fn get(&self, index: usize) -> Result<bool> {
    Ok(index == 1)
  }

  fn length(&self) -> usize {
    3
  }
}

use crate::core::search::weight::Weight;
