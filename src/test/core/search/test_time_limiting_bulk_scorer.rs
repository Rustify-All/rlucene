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
use crate::core::index::directory_reader;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::query_timeout::{QueryTimeout, QueryTimeoutEnum};
use crate::core::index::term::Term;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::search::collector::Collector;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::simple_collector::SimpleCollector;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::Weight;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_searcher_with_reader,
  new_text_field, random,
};

use crate::core::search::bulk_scorer::BulkScorer;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::time_limiting_bulk_scorer::{INTERVAL, TimeLimitingBulkScorer};
use crate::core::util::bits::{Bits, MatchAllBits};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::sync::atomic::AtomicI32;

#[allow(dead_code)] // for quick search
struct TestTimeLimitingBulkScorer;

#[test]
fn test_time_limiting_bulk_scorer() -> Result<()> {
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;

  let analyzer = MockAnalyzer::new(&mut random);
  let writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, analyzer)?,
  )?;

  let n = 10000;
  let mut field_to_type = HashMap::new();

  for _ in 0..n {
    let mut d = Document::new();
    d.add(new_text_field(
      &mut random,
      "default",
      "ones ",
      Store::Yes,
      &mut field_to_type,
    )?);
    writer.add_document(d)?;
  }

  writer.force_merge(1)?;
  writer.commit()?;
  writer.close()?;

  let query = TermQuery::new(Term::from_text("default", "ones"));
  let directory_reader = directory_reader::open(directory.clone())?;
  let mut searcher = new_searcher_with_reader(directory_reader)?;
  searcher.set_timeout(QueryTimeoutEnum::Custom(Box::new(QueryTimeoutImpl::new(
    10,
  ))));

  let top = searcher.search(query, n)?;
  let hits = top.score_docs;

  let b = searcher.timeout();
  assert!(
    !hits.is_empty() && hits.len() < n && b,
    "Partial result and is aborted is true"
  );
  Ok(())
}
#[test]
fn test_exponential_rate() -> Result<()> {
  let max_docs = NO_MORE_DOCS - 1;
  let bulk_scorer = BulkScorerImpl::new(max_docs);
  let qt = QueryTimeoutImpl::new(-1);
  let mut scorer = TimeLimitingBulkScorer::new(bulk_scorer, &qt);
  let mut c = LeafCollectorImpl;
  let bits = MatchAllBits::new(i32::MAX as usize);
  scorer.score(&mut c, Some(&bits), 0, max_docs)?;

  Ok(())
}

#[derive(Default)]
struct LeafCollectorImpl;

impl Collector for LeafCollectorImpl {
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

impl LeafCollector for LeafCollectorImpl {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, _doc: i32, _scorer: &mut SC) -> Result<()> {
    Ok(())
  }
}

impl Display for LeafCollectorImpl {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl SimpleCollector for LeafCollectorImpl {}

struct QueryTimeoutImpl {
  counter: AtomicI32,
  time_allowed: i32,
}
impl QueryTimeoutImpl {
  fn new(time_allowed: i32) -> Self {
    Self {
      counter: AtomicI32::new(0),
      time_allowed,
    }
  }
}
impl QueryTimeout for QueryTimeoutImpl {
  fn should_exit(&self) -> bool {
    let v = self
      .counter
      .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
      + 1;
    v == self.time_allowed
  }
}
pub(crate) struct BulkScorerImpl {
  expected_interval: i32,
  last_max: i32,
  last_interval: i32,
  max_docs: i32,
}
impl BulkScorerImpl {
  pub(crate) fn new(max_docs: i32) -> Self {
    Self {
      expected_interval: INTERVAL,
      last_max: 0,
      last_interval: 0,
      max_docs,
    }
  }
}
impl BulkScorer for BulkScorerImpl {
  fn score<LC: LeafCollector, AB: Bits + ?Sized>(
    &mut self,
    _collector: &mut LC,
    _accept_docs: Option<&AB>,
    min: i32,
    max: i32,
  ) -> Result<i32> {
    let difference = max - min;

    // Intervals must be contiguous and must not shrink due to integer overflow.
    assert!(difference >= self.last_interval, "Rate should only go up");
    assert_eq!(self.last_max, min, "Documents skipped");
    // Only the final chunk may be shorter than the expected step.
    assert!(
      if max == self.max_docs {
        self.expected_interval >= difference
      } else {
        self.expected_interval == difference
      },
      "Incorrect rate encountered"
    );

    self.last_max = max;
    self.last_interval = difference;
    // use integer sum since the exponential growth formula yields different result due to
    // rounding
    self.expected_interval += self.expected_interval / 2;
    // If the addition wraps to a negative interval, reuse the previous one.
    if self.expected_interval < 0 {
      self.expected_interval = self.last_interval;
    }

    Ok(max)
  }

  fn cost(&mut self) -> Result<i64> {
    Ok(1)
  }
}
