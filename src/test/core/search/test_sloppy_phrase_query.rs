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
use crate::core::document::fields::Fields;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LRNormNumericDocValues;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::search::collector::Collector;
use crate::core::search::collector_manager::CollectorManager;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::phrase_matcher::PhraseMatcher;
use crate::core::search::phrase_query;
use crate::core::search::phrase_query::{Builder as PhraseQueryBuilder, PhraseQuery};
use crate::core::search::phrase_scorer::PhraseScorer;
use crate::core::search::phrase_weight::PhraseWeightBase;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::simple_collector::SimpleCollector;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::search::weight::Weight;
use crate::core::util::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::DefaultIRCRC;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_field, new_index_writer_config_with_analyzer, new_searcher_with_reader,
  random,
};
use rand_chacha::rand_core::Rng;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};

#[allow(dead_code)]
pub struct TestSloppyPhraseQuery;
macro_rules! s_1 {
  () => {
    "A A A"
  };
}

macro_rules! s_2 {
  () => {
    "A 1 2 3 A 4 5 6 A"
  };
}
const DOC_1: &str = concat!("X ", s_1!(), " Y");
const DOC_2: &str = concat!("X ", s_2!(), " Y");
const DOC_3: &str = concat!("X ", s_1!(), " A Y");
const DOC_1_B: &str = concat!("X ", s_1!(), " Y N N N N ", s_1!(), " Z");
const DOC_2_B: &str = concat!("X ", s_2!(), " Y N N N N ", s_2!(), " Z");
const DOC_3_B: &str = concat!("X ", s_1!(), " A Y N N N N ", s_1!(), " A Y");
const DOC_4: &str = "A A X A X B A X B B A A X B A A";
const DOC_5_3: &str = "H H H X X X H H H X X X H H H";
const DOC_5_4: &str = "H H H H";

const QUERY_1: &str = s_1!();
const QUERY_2: &str = s_2!();
const QUERY_4: &str = "X A A";
const QUERY_5_4: &str = "H H H H";

#[test]
/// Only the third run of A terms in `DOC_4` matches `QUERY_4` at distance
/// one. Every positive slop must find it.
fn test_doc4_query4_all_slops_should_match() -> Result<()> {
  let mut random = random();
  for slop in 0..30 {
    check_phrase_query(
      &mut random,
      make_document(DOC_4)?,
      make_phrase_query(QUERY_4)?,
      slop,
      if slop < 1 { 0 } else { 1 },
    )?;
  }
  Ok(())
}

#[test]
/// `QUERY_1` occurs exactly in `DOC_1` and must match at every slop.
/// Before LUCENE-1310, slop one failed.
fn test_doc1_query1_all_slops_should_match() -> Result<()> {
  let mut random = random();
  for slop in 0..30 {
    let freq1 = check_phrase_query(
      &mut random,
      make_document(DOC_1)?,
      make_phrase_query(QUERY_1)?,
      slop,
      1,
    )?;
    let freq2 = check_phrase_query(
      &mut random,
      make_document(DOC_1_B)?,
      make_phrase_query(QUERY_1)?,
      slop,
      1,
    )?;
    assert!(
      freq2 > freq1,
      "slop={slop} freq2={freq2} should be greater than freq1 {freq1}"
    );
  }
  Ok(())
}

#[test]
/// The minimum slop for `QUERY_1` in `DOC_2` is six. Before LUCENE-1310
/// it took seven.
fn test_doc2_query1_slop_6_or_more_should_match() -> Result<()> {
  let mut random = random();
  for slop in 0..30 {
    let expected = if slop < 6 { 0 } else { 1 };
    let freq1 = check_phrase_query(
      &mut random,
      make_document(DOC_2)?,
      make_phrase_query(QUERY_1)?,
      slop,
      expected,
    )?;
    if expected > 0 {
      let freq2 = check_phrase_query(
        &mut random,
        make_document(DOC_2_B)?,
        make_phrase_query(QUERY_1)?,
        slop,
        1,
      )?;
      assert!(
        freq2 > freq1,
        "slop={slop} freq2={freq2} should be greater than freq1 {freq1}"
      );
    }
  }
  Ok(())
}

#[test]
/// `QUERY_2` occurs exactly in `DOC_2`. Before LUCENE-1310 it matched
/// at slop zero and at eight or more, missing slops one through seven.
fn test_doc2_query2_all_slops_should_match() -> Result<()> {
  let mut random = random();
  for slop in 0..30 {
    let freq1 = check_phrase_query(
      &mut random,
      make_document(DOC_2)?,
      make_phrase_query(QUERY_2)?,
      slop,
      1,
    )?;
    let freq2 = check_phrase_query(
      &mut random,
      make_document(DOC_2_B)?,
      make_phrase_query(QUERY_2)?,
      slop,
      1,
    )?;
    assert!(
      freq2 > freq1,
      "slop={slop} freq2={freq2} should be greater than freq1 {freq1}"
    );
  }
  Ok(())
}

#[test]
/// The exact occurrence of `QUERY_1` in `DOC_3` must match at every slop.
fn test_doc3_query1_all_slops_should_match() -> Result<()> {
  let mut random = random();
  for slop in 0..30 {
    let freq1 = check_phrase_query(
      &mut random,
      make_document(DOC_3)?,
      make_phrase_query(QUERY_1)?,
      slop,
      1,
    )?;
    let freq2 = check_phrase_query(
      &mut random,
      make_document(DOC_3_B)?,
      make_phrase_query(QUERY_1)?,
      slop,
      1,
    )?;
    assert!(
      freq2 > freq1,
      "slop={slop} freq2={freq2} should be greater than freq1 {freq1}"
    );
  }
  Ok(())
}

#[test]
/// Checks that the match for `QUERY_5` in `DOC_5` stays consistent as
/// slop changes (LUCENE-3412).
fn test_doc5_query5_any_slop_should_be_consistent() -> Result<()> {
  let mut random = random();
  let n_repeats = 5;
  for slop in 0..3 {
    for _ in 0..n_repeats {
      // This document must match consistently for every tested slop.
      check_phrase_query(
        &mut random,
        make_document(DOC_5_4)?,
        make_phrase_query(QUERY_5_4)?,
        slop,
        1,
      )?;
    }
    for _ in 0..n_repeats {
      // This document must consistently fail to match.
      check_phrase_query(
        &mut random,
        make_document(DOC_5_3)?,
        make_phrase_query(QUERY_5_4)?,
        slop,
        0,
      )?;
    }
  }
  Ok(())
}
fn check_phrase_query<R>(
  random: &mut R,
  doc: Document,
  query: PhraseQuery,
  slop: usize,
  expected_num_results: i32,
) -> Result<f32>
where
  R: Rng + ?Sized,
{
  let mut builder = PhraseQueryBuilder::new();
  for (term, position) in query.get_terms().iter().zip(query.get_positions()) {
    builder.add(term.clone(), *position)?;
  }
  builder.set_slop(slop);
  let query = builder.build()?;

  let dir = new_directory_shared(random)?;
  let analyzer = MockAnalyzer::with_automaton(random, mock_tokenizer::WHITESPACE.clone(), false);
  let config = new_index_writer_config_with_analyzer(random, analyzer)?;
  let writer = RandomIndexWriter::with_config(random, dir.clone(), config);
  writer.add_document(random, doc)?;
  let reader = writer.get_reader(random)?;
  let searcher = new_searcher_with_reader(reader)?;
  let result = searcher.search_with_collector_manager(query.clone(), &MaxFreqCollectorManager)?;
  assert_eq!(
    expected_num_results, result.total_hits,
    "slop: {slop} query: {query:?} Wrong number of hits"
  );

  writer.close(random)?;
  // Compare the maximum phrase frequency. Even without norms, different token distributions and
  // lengths change index statistics and can make score comparisons fragile.
  Ok(result.max)
}

/// Checks that no match receives an infinite score.
fn assert_sane_scoring<R>(
  random: &mut R,
  pq: PhraseQuery,
  searcher: &crate::test_framework::core::util::DefaultIndexSearchCR,
) -> Result<()>
where
  R: Rng + ?Sized,
{
  searcher.search_with_collector_manager(pq.clone(), &SaneScoringCollectorManager)?;
  QueryUtils::check_from_searcher(random, pq, searcher)?;
  Ok(())
}

fn make_document(doc_text: &str) -> Result<Document> {
  let mut doc = Document::new();
  let mut custom_type = FieldType::from_ref(&*crate::core::document::text_field::TYPE_NOT_STORED)?;
  custom_type.set_omit_norms(true)?;
  let f = Field::new("f", doc_text, custom_type);
  doc.add(f);
  Ok(doc)
}

fn make_phrase_query(terms: &str) -> Result<PhraseQuery> {
  PhraseQuery::from_terms(0, "f", terms.split_whitespace())
}

#[derive(Default)]
struct QueryResult {
  max: f32,
  total_hits: i32,
}

struct MaxFreqCollectorManager;

impl CollectorManager for MaxFreqCollectorManager {
  type C = MaxFreqCollector;
  type T = QueryResult;

  fn new_collector(&self) -> Result<Self::C> {
    Ok(MaxFreqCollector::default())
  }

  fn reduce(&self, collectors: Vec<Self::C>) -> Result<Self::T> {
    let mut result = QueryResult::default();
    for collector in collectors {
      result.max = CoreHelper::max_f32(result.max, collector.max);
      result.total_hits += collector.total_hits;
    }
    Ok(result)
  }
}

#[derive(Default)]
struct MaxFreqCollector {
  max: f32,
  total_hits: i32,
}

impl Collector for MaxFreqCollector {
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
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    SimpleCollector::do_set_next_reader(self, context)?;
    Ok(self)
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::Complete
  }
}

impl LeafCollector for MaxFreqCollector {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, _doc: i32, scorer: &mut SC) -> Result<()> {
    self.total_hits += 1;
    type Base = phrase_query::PhraseQueryWeightBase;
    type IE = <Base as PhraseWeightBase>::IE<IRCLeafReader<DefaultIRCRC>>;
    type SS = <Base as PhraseWeightBase>::SimScorer;
    type Exact = PhraseScorer<
      crate::core::search::exact_phrase_matcher::ExactPhraseMatcher<IE, SS>,
      LRNormNumericDocValues<IRCLeafReader<DefaultIRCRC>>,
    >;
    type Sloppy = PhraseScorer<
      crate::core::search::sloppy_phrase_matcher::SloppyPhraseMatcher<IE, SS>,
      LRNormNumericDocValues<IRCLeafReader<DefaultIRCRC>>,
    >;
    let scorer = scorer.as_any();
    let matcher: &mut dyn PhraseMatcher = if scorer.is::<Exact>() {
      &mut scorer
        .downcast_mut::<Exact>()
        .unwrap()
        .disi
        .two_phase_iterator
        .matcher
    } else {
      &mut scorer
        .downcast_mut::<Sloppy>()
        .unwrap()
        .disi
        .two_phase_iterator
        .matcher
    };
    let mut freq = matcher.sloppy_weight();
    loop {
      if !matcher.next_match()? {
        break;
      }
      freq += matcher.sloppy_weight();
    }
    self.max = CoreHelper::max_f32(self.max, freq);
    Ok(())
  }
}

impl SimpleCollector for MaxFreqCollector {}

impl Display for MaxFreqCollector {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

struct SaneScoringCollectorManager;

impl CollectorManager for SaneScoringCollectorManager {
  type C = SaneScoringCollector;
  type T = ();

  fn new_collector(&self) -> Result<Self::C> {
    Ok(SaneScoringCollector)
  }

  fn reduce(&self, _collectors: Vec<Self::C>) -> Result<Self::T> {
    Ok(())
  }
}

struct SaneScoringCollector;

impl Collector for SaneScoringCollector {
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
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext,
    W: Weight<IRC, SIM> + ?Sized,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    SimpleCollector::do_set_next_reader(self, context)?;
    Ok(self)
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::Complete
  }
}

impl LeafCollector for SaneScoringCollector {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, _doc: i32, scorer: &mut SC) -> Result<()> {
    assert!(!scorer.score()?.is_infinite());
    Ok(())
  }
}

impl SimpleCollector for SaneScoringCollector {}

impl Display for SaneScoringCollector {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}
// LUCENE-3215. Check how increasing slop handles gaps in the query.
#[test]
fn test_slop_with_holes() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut custom_type = FieldType::from_ref(&*crate::core::document::text_field::TYPE_NOT_STORED)?;
  custom_type.set_omit_norms(true)?;
  let mut doc = Document::new();
  doc.add(Field::new("lyrics", "", custom_type));
  writer.add_document(&mut random, &mut doc)?;

  match doc.get_field_mut("lyrics") {
    Some(Fields::Field(field)) => field.set_string_value("drug drug")?,
    _ => panic!("expected field"),
  }
  writer.add_document(&mut random, &mut doc)?;

  match doc.get_field_mut("lyrics") {
    Some(Fields::Field(field)) => field.set_string_value("drug druggy drug")?,
    _ => panic!("expected field"),
  }
  writer.add_document(&mut random, &mut doc)?;

  match doc.get_field_mut("lyrics") {
    Some(Fields::Field(field)) => field.set_string_value("drug druggy druggy drug")?,
    _ => panic!("expected field"),
  }
  writer.add_document(&mut random, &mut doc)?;

  match doc.get_field_mut("lyrics") {
    Some(Fields::Field(field)) => field.set_string_value("drug druggy drug druggy drug")?,
    _ => panic!("expected field"),
  }
  writer.add_document(&mut random, &mut doc)?;

  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  let searcher = new_searcher_with_reader(reader)?;

  let mut builder = PhraseQueryBuilder::new();
  builder.add(Term::from_text("lyrics", "drug"), 1)?;
  builder.add(Term::from_text("lyrics", "drug"), 4)?;
  let pq = builder.clone().build()?;
  // Positions 1 and 4 require two intervening positions before any slop is allowed.
  assert_eq!(1, searcher.search(pq, 4)?.total_hits().value());
  builder.set_slop(1);
  let pq = builder.clone().build()?;
  assert_eq!(3, searcher.search(pq, 4)?.total_hits().value());
  builder.set_slop(2);
  let pq = builder.build()?;
  assert_eq!(4, searcher.search(pq, 4)?.total_hits().value());

  Ok(())
}

#[test]
fn test_infinite_freq1() -> Result<()> {
  // LUCENE-3215. Repeated terms must still produce finite scores.
  let mut random = random();
  let document = "drug druggy drug drug drug";

  let dir = new_directory_shared(&mut random)?;
  let iw = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();
  let field_type = FieldType::from_ref(&*crate::core::document::text_field::TYPE_NOT_STORED)?;
  let mut field_to_type = HashMap::new();
  doc.add(new_field(
    &mut random,
    "lyrics",
    document,
    &field_type,
    &mut field_to_type,
  )?);
  iw.add_document(&mut random, doc)?;
  let ir = iw.get_reader(&mut random)?;
  iw.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir)?;

  let mut builder = PhraseQueryBuilder::new();
  builder.add(Term::from_text("lyrics", "drug"), 1)?;
  builder.add(Term::from_text("lyrics", "drug"), 3)?;
  builder.set_slop(1);
  let pq = builder.build()?;

  // One intervening position and a slop of one must still give a finite frequency.
  assert_sane_scoring(&mut random, pq, &searcher)?;

  Ok(())
}
#[test]
fn test_infinite_freq2() -> Result<()> {
  // Exercise the same finite-score check on longer text.
  let mut random = random();
  let document = "So much fun to be had in my head \
                No more sunshine \
                So much fun just lying in my bed \
                No more sunshine \
                I can't face the sunlight and the dirt outside \
                Wanna stay in 666 where this darkness don't lie \
                Drug drug druggy \
                Got a feeling sweet like honey \
                Drug drug druggy \
                Need sensation like my baby \
                Show me your scars you're so aware \
                I'm not barbaric I just care \
                Drug drug drug \
                I need a reflection to prove I exist \
                No more sunshine \
                I am a victim of designer blitz \
                No more sunshine \
                Dance like a robot when you're chained at the knee \
                The C.I.A say you're all they'll ever need \
                Drug drug druggy \
                Got a feeling sweet like honey \
                Drug drug druggy \
                Need sensation like my baby \
                Snort your lines you're so aware \
                I'm not barbaric I just care \
                Drug drug druggy \
                Got a feeling sweet like honey \
                Drug drug druggy \
                Need sensation like my baby";
  let dir = new_directory_shared(&mut random)?;
  let iw = RandomIndexWriter::new(&mut random, dir.clone())?;

  let mut field_to_type = HashMap::new();
  let mut doc = Document::new();
  doc.add(new_field(
    &mut random,
    "lyrics",
    document,
    &FieldType::from_ref(&*crate::core::document::text_field::TYPE_NOT_STORED)?,
    &mut field_to_type,
  )?);
  iw.add_document(&mut random, doc)?;

  let ir = iw.get_reader(&mut random)?;
  iw.close(&mut random)?;

  let searcher = new_searcher_with_reader(ir)?;

  let mut builder = phrase_query::Builder::new();
  builder.add(Term::from_text("lyrics", "drug"), 1)?;
  builder.add(Term::from_text("lyrics", "drug"), 4)?;
  builder.set_slop(5);
  let pq = builder.build()?;

  // Two intervening positions separate the repeated terms, with slop 5.
  assert_sane_scoring(&mut random, pq, &searcher)?;

  Ok(())
}
