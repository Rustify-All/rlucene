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
use crate::core::search::approximation_disi::ApproximationBitSetAccess;
use crate::core::search::approximation_disi::ApproximationDISI;
use crate::core::search::constant_score_scorer::{
  ConstantScoreDisiScorer, ConstantScoreTwoPhaseScorer,
};
use crate::core::search::doc_id_set_iterator::BitSetIteratorAccess;

use crate::test_framework::core::search::test_scorer::TestScorer;

use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::standard_directory_reader::StandardDirectoryReader;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::{BooleanQuery, Builder};
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::constant_score_scorer::ConstantScoreScorer;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::dummy::dummy_disi::DummyDISI;
use crate::core::search::dummy::dummy_two_phase_iterator::DummyTwoPhaseIterator;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::search::query::Query;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, ScorerEnum2, TwoPhaseState};
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_score_doc_collector_manager::TopScoreDocCollectorManager;
use crate::core::search::total_hits::Relation::GreaterThanOrEqualTo;
use crate::core::search::two_phase_iterator::TwoPhaseIterator;
use crate::core::store::directory::{DirEnum, Directory};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_index_writer_config_with_analyzer,
  new_log_merge_policy, new_log_merge_policy_with_cfs, new_searcher_with_reader, new_text_field,
  random,
};
use rand::{Rng, RngExt};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;

#[allow(dead_code)] // for quick search
struct TestConstantScoreScorer;
pub static FIELD: &str = "f";

pub static VALUES: &[&str] = &[
  "foo",
  "bar",
  "foo bar",
  "bar foo",
  "foo not bar",
  "bar foo bar",
  "azerty",
];

pub static TERM_QUERY: LazyLock<BooleanQuery> = LazyLock::new(|| {
  let mut builder = Builder::new();
  builder
    .add(TermQuery::new(Term::from_text(FIELD, "foo")), Occur::Must)
    .unwrap();
  builder
    .add(TermQuery::new(Term::from_text(FIELD, "bar")), Occur::Must)
    .unwrap();
  builder.build()
});

pub static PHRASE_QUERY: LazyLock<PhraseQuery> =
  LazyLock::new(|| PhraseQuery::from_terms_no_slop(FIELD, ["foo", "bar"]).unwrap());
#[test]
fn test_matching_score_mode_complete() -> Result<()> {
  let mut random = random();
  test_matching(&mut random, ScoreMode::Complete)
}

#[test]
fn test_matching_score_mode_complete_no_scores() -> Result<()> {
  let mut random = random();
  test_matching(&mut random, ScoreMode::CompleteNoScores)
}
fn test_matching<R>(random: &mut R, score_mode: ScoreMode) -> Result<()>
where
  R: Rng + ?Sized,
{
  let index = TestConstantScoreScorerIndex::new(random)?;
  let result = (|| -> Result<()> {
    let mut scorer = index.constant_score_scorer(TERM_QUERY.clone(), 1.0, score_mode)?;

    let mut doc;

    // The first conjunction hit contains "foo bar".
    doc = scorer.next_doc()?;
    assert_eq!(2, doc);
    assert!((scorer.score()? - 1.0).abs() <= 0.0);

    // Updating the threshold must leave the iterator on its current hit.
    scorer.set_min_competitive_score(2.0)?;
    assert_eq!(doc, (scorer).scoring_doc_id()?);
    assert_eq!(doc, (scorer).scoring_doc_id()?);
    assert!((scorer.score()? - 1.0).abs() <= 0.0);

    // "bar foo" contains both terms in the opposite order.
    doc = scorer.next_doc()?;
    assert_eq!(3, doc);
    assert!((scorer.score()? - 1.0).abs() <= 0.0);

    // The conjunction also matches "foo not bar" despite the gap.
    doc = scorer.next_doc()?;
    assert_eq!(4, doc);
    assert!((scorer.score()? - 1.0).abs() <= 0.0);

    // "foo bar foo" supplies the last match.
    doc = scorer.next_doc()?;
    assert_eq!(5, doc);
    assert!((scorer.score()? - 1.0).abs() <= 0.0);

    doc = scorer.next_doc()?;
    assert_eq!(NO_MORE_DOCS, doc);

    Ok(())
  })();
  IOUtils::use_or_suppress_result(result, index.close())
}

#[test]
fn test_matching_score_mode_top_scores() -> Result<()> {
  let mut random = random();
  let index = TestConstantScoreScorerIndex::new(&mut random)?;
  let result = (|| -> Result<()> {
    let mut scorer = index.constant_score_scorer(TERM_QUERY.clone(), 1.0, ScoreMode::TopScores)?;

    let mut doc;

    // Start on "foo bar" before raising the competitive threshold.
    doc = scorer.next_doc()?;
    assert_eq!(2, doc);
    assert_eq!(1.0, scorer.score()?);

    scorer.set_min_competitive_score(2.0)?;
    assert_eq!(doc, (scorer).scoring_doc_id()?);
    assert_eq!(doc, (scorer).scoring_doc_id()?);
    assert_eq!(1.0, scorer.score()?);

    doc = scorer.next_doc()?;
    assert_eq!(NO_MORE_DOCS, doc);

    Ok(())
  })();
  IOUtils::use_or_suppress_result(result, index.close())
}
#[test]
fn test_two_phase_matching_score_mode_complete() -> Result<()> {
  let mut random = random();
  test_two_phase_matching(&mut random, ScoreMode::Complete)
}

#[test]
fn test_two_phase_matching_score_mode_complete_no_scores() -> Result<()> {
  let mut random = random();
  test_two_phase_matching(&mut random, ScoreMode::CompleteNoScores)
}

fn test_two_phase_matching<R>(random: &mut R, score_mode: ScoreMode) -> Result<()>
where
  R: Rng + ?Sized,
{
  let index = TestConstantScoreScorerIndex::new(random)?;
  let result = (|| -> Result<()> {
    let mut scorer = index.constant_score_scorer(PHRASE_QUERY.clone(), 1.0, score_mode)?;

    let mut doc;

    // The first exact phrase match is "foo bar".
    doc = scorer.next_doc()?;
    assert_eq!(2, doc);
    assert_eq!(1.0, scorer.score()?);

    // Changing the threshold must preserve the current position.
    scorer.set_min_competitive_score(2.0)?;
    assert_eq!(doc, (scorer).scoring_doc_id()?);
    assert_eq!(doc, (scorer).scoring_doc_id()?);
    assert_eq!(1.0, scorer.score()?);

    // "foo not bar" passes the approximation but fails phrase confirmation. The next exact match
    // is "foo bar foo".
    doc = scorer.next_doc()?;
    assert_eq!(5, doc);
    assert_eq!(1.0, scorer.score()?);

    doc = scorer.next_doc()?;
    assert_eq!(NO_MORE_DOCS, doc);

    Ok(())
  })();
  IOUtils::use_or_suppress_result(result, index.close())
}
#[test]
fn test_two_phase_matching_score_mode_top_scores() -> Result<()> {
  let mut random = random();
  let index = TestConstantScoreScorerIndex::new(&mut random)?;
  let result = (|| -> Result<()> {
    let mut scorer =
      index.constant_score_scorer(PHRASE_QUERY.clone(), 1.0, ScoreMode::TopScores)?;

    let mut doc;

    // Position on "foo bar" before making all subsequent matches noncompetitive.
    doc = scorer.next_doc()?;
    assert_eq!(2, doc);
    assert_eq!(1.0, scorer.score()?);

    scorer.set_min_competitive_score(2.0)?;
    assert_eq!(doc, (scorer).scoring_doc_id()?);
    assert_eq!(doc, (scorer).scoring_doc_id()?);
    assert_eq!(1.0, scorer.score()?);

    doc = scorer.next_doc()?;
    assert_eq!(NO_MORE_DOCS, doc);

    Ok(())
  })();
  IOUtils::use_or_suppress_result(result, index.close())
}
struct TestConstantScoreScorerIndex {
  directory: Arc<DirEnum>,
  reader: Arc<StandardDirectoryReader<DirEnum>>,
}

impl TestConstantScoreScorerIndex {
  fn new<R>(random: &mut R) -> Result<Self>
  where
    R: Rng + ?Sized,
  {
    let directory = new_directory_shared(random)?;

    let mut iwc = new_index_writer_config(random)?;
    let use_cfs = random.random_bool(0.5);
    iwc.set_merge_policy(new_log_merge_policy_with_cfs(random, use_cfs)?);

    let writer = RandomIndexWriter::with_config(random, directory.clone(), iwc);
    let mut field_to_type = HashMap::new();

    for value in VALUES.iter() {
      let mut doc = Document::new();
      doc.add(new_text_field(
        random,
        FIELD,
        *value,
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document(random, doc)?;
    }

    writer.force_merge(random, 1)?;
    let reader = writer.get_reader(random)?;
    writer.close(random)?;
    Ok(Self {
      directory,
      reader: Arc::new(reader),
    })
  }

  fn constant_score_scorer<T>(
    &self,
    query: T,
    score: f32,
    score_mode: ScoreMode,
  ) -> Result<Scorers<crate::core::search::similarities_impl::bm25_similarity::BM25Similarity>>
  where
    T: Into<Query>,
  {
    let searcher = new_searcher_with_reader(self.reader.clone())?;
    let weight = searcher.create_weight(ConstantScoreQuery::new(query.into()), score_mode, 1.0)?;

    let leaves = searcher.get_top_reader_context().leaves()?;
    assert_eq!(1, leaves.len());

    let context = &leaves[0];
    let scorer = weight
      .scorer(context, &searcher)?
      .ok_or_else(|| LuceneError::illegal_state("scorer is None"))?;
    let has_tpi = scorer.has_two_phase_iterator() == TwoPhaseState::Yes;
    if has_tpi {
      Ok(ScorerEnum2::A(ConstantScoreScorer::from_tpi(
        score, score_mode, scorer,
      )))
    } else {
      Ok(ScorerEnum2::B(ConstantScoreScorer::from_disi(
        score, score_mode, scorer,
      )))
    }
  }

  fn close(&self) -> Result<()> {
    self.reader.close()?;
    self.directory.close()
  }
}
#[test]
fn test_early_termination() -> Result<()> {
  let mut random = random();

  let analyzer = MockAnalyzer::new(&mut random);
  let dir = new_directory_shared(&mut random)?;

  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_max_buffered_docs(2);
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);

  let iw = IndexWriter::new(dir.clone(), iwc)?;

  let num_docs = 50;
  let mut field_to_type = HashMap::new();

  for i in 0..num_docs {
    let mut doc = Document::new();
    let value = if i % 2 == 0 { "foo bar" } else { "baz" };
    doc.add(new_text_field(
      &mut random,
      "key",
      value,
      Store::Yes,
      &mut field_to_type,
    )?);
    iw.add_document(doc)?;
  }

  let ir = directory_reader::open_from_writer(&iw)?;

  // Check the exact number of visited hits with a single searcher.
  let is = new_searcher_with_reader(ir)?;

  let mut c = TopScoreDocCollectorManager::new(10, 10)?;
  let top_docs = is.search_with_collector_manager(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("key", "foo"))),
    &c,
  )?;
  assert_eq!(11, top_docs.total_hits.value());
  assert_eq!(GreaterThanOrEqualTo, top_docs.total_hits.relation());

  c = TopScoreDocCollectorManager::new(10, 10)?;
  let mut builder = Builder::new();
  builder.add(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("key", "foo"))),
    Occur::Should,
  )?;
  builder.add(
    ConstantScoreQuery::new(TermQuery::new(Term::from_text("key", "bar"))),
    Occur::Filter,
  )?;
  let query = builder.build();

  let top_docs = is.search_with_collector_manager(query, &c)?;
  assert_eq!(11, top_docs.total_hits.value());
  assert_eq!(GreaterThanOrEqualTo, top_docs.total_hits.relation());

  iw.close()?;
  Ok(())
}
type ConcreteQueryScorer<
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = crate::core::search::query::QueryWeightSsScorer<
  crate::core::index::index_reader::IndexReaderContextType<Arc<StandardDirectoryReader<DirEnum>>>,
  SIM,
>;
type Scorers<SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity> =
  ScorerEnum2<
    ConstantScoreTwoPhaseScorer<ConcreteQueryScorer<SIM>>,
    ConstantScoreDisiScorer<ConcreteQueryScorer<SIM>>,
  >;

struct EvenDocs {
  approximation: crate::core::search::doc_id_set_iterator::AllDISI,
}

impl ApproximationDISI for EvenDocs {
  fn approx_doc_id(&self) -> i32 {
    self.approximation.doc_id()
  }

  fn approx_next_doc(&mut self) -> Result<i32> {
    self.approximation.next_doc()
  }

  fn approx_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation.advance(target)
  }

  fn approx_slow_advance(&mut self, target: i32) -> Result<i32> {
    self.approximation.slow_advance(target)
  }

  fn approx_cost(&self) -> Result<i64> {
    self.approximation.cost()
  }
}

impl ApproximationBitSetAccess for EvenDocs {
  fn approx_is_bit_iter(&self) -> bool {
    self.approximation.is_bit_iter()
  }

  fn approx_get(&self, index: usize) -> Result<bool> {
    self.approximation.get(index)
  }

  fn approx_set_doc_id(&mut self, doc: i32) -> Result<()> {
    self.approximation.set_doc_id(doc)
  }

  fn approx_bit_set_length(&self) -> Result<usize> {
    self.approximation.bit_set_length()
  }
}

impl TwoPhaseIterator for EvenDocs {
  fn matches(&mut self) -> Result<bool> {
    Ok(self.approximation.doc_id() % 2 == 0)
  }
  fn match_cost(&self) -> f32 {
    1.0
  }
}

fn even_docs_scorer(mode: ScoreMode) -> ConstantScoreTwoPhaseScorer<EvenDocs> {
  ConstantScoreScorer::from_tpi(
    1.0,
    mode,
    EvenDocs {
      approximation: crate::core::search::doc_id_set_iterator::AllDISI::new(6),
    },
  )
}

#[test]
fn test_concrete_owned_iterator_keeps_cursor_and_filters_candidates() -> Result<()> {
  for mode in [
    ScoreMode::Complete,
    ScoreMode::CompleteNoScores,
    ScoreMode::TopScores,
  ] {
    let mut scorer = even_docs_scorer(mode);
    assert_eq!(0, scorer.next_doc()?);
    let mut iterator = scorer;
    assert_eq!(0, iterator.doc_id());
    assert_eq!(2, iterator.next_doc()?);
    assert_eq!(4, iterator.advance(3)?);
    assert_eq!(NO_MORE_DOCS, iterator.next_doc()?);
  }
  Ok(())
}

#[test]
fn test_concrete_owned_two_phase_keeps_approximation_and_confirmation_separate() -> Result<()> {
  for mode in [
    ScoreMode::Complete,
    ScoreMode::CompleteNoScores,
    ScoreMode::TopScores,
  ] {
    let mut scorer = even_docs_scorer(mode);
    assert_eq!(2, scorer.advance(1)?);
    let mut iterator = scorer;
    assert_eq!(2, iterator.approx_doc_id());
    assert_eq!(3, iterator.approx_next_doc()?);
    assert!(!iterator.matches()?);
    assert_eq!(4, iterator.approx_next_doc()?);
    assert!(iterator.matches()?);
  }
  Ok(())
}

#[test]
fn test_concrete_owned_two_phase_keeps_top_scores_termination() -> Result<()> {
  let mut scorer = even_docs_scorer(ScoreMode::TopScores);
  assert_eq!(0, scorer.next_doc()?);
  scorer.set_min_competitive_score(2.0)?;
  let mut iterator = scorer;
  assert_eq!(NO_MORE_DOCS, iterator.approx_next_doc()?);
  Ok(())
}

#[test]
fn test_concrete_owned_transfers_through_box_and_enum_keep_cursor() -> Result<()> {
  let mut scorer = Box::new(even_docs_scorer(ScoreMode::Complete));
  assert_eq!(2, scorer.advance(1)?);
  let mut iterator = scorer;
  assert_eq!(2, iterator.doc_id());
  assert_eq!(4, iterator.next_doc()?);

  type Scorers =
    ScorerEnum2<ConstantScoreTwoPhaseScorer<EvenDocs>, ConstantScoreTwoPhaseScorer<EvenDocs>>;
  for mut scorer in [
    Scorers::A(even_docs_scorer(ScoreMode::Complete)),
    Scorers::B(even_docs_scorer(ScoreMode::TopScores)),
  ] {
    assert_eq!(2, scorer.advance(1)?);
    let mut iterator = scorer;
    assert_eq!(2, iterator.doc_id());
    assert_eq!(4, iterator.next_doc()?);
  }
  Ok(())
}

#[test]
fn test_concrete_owned_transfers_through_dynamic_boundary_keep_cursor() -> Result<()> {
  let mut scorer: Box<dyn TestScorer> = Box::new(even_docs_scorer(ScoreMode::Complete));
  assert_eq!(2, scorer.advance(1)?);
  let mut iterator = scorer;
  assert_eq!(2, iterator.doc_id());
  assert_eq!(4, iterator.next_doc()?);

  let mut scorer: Box<dyn TestScorer> = Box::new(even_docs_scorer(ScoreMode::Complete));
  assert_eq!(2, scorer.advance(1)?);
  let mut iterator = scorer;
  assert_eq!(2, iterator.approx_doc_id());
  assert_eq!(3, iterator.approx_next_doc()?);
  assert!(!iterator.matches()?);
  assert_eq!(4, iterator.approx_next_doc()?);
  assert!(iterator.matches()?);
  Ok(())
}

use crate::core::search::weight::Weight;
