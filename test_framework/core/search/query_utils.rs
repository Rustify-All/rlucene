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
use crate::test_framework::core::search::test_scorer::TestScorer;

use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::bulk_scorer::BulkScorer;
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::doc_id_stream::DocIdStream;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::query::{Query, QueryWeight};
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::Scorer;
use crate::core::search::simple_collector::SimpleCollector;
use crate::core::search::weight::Weight;
use crate::core::util::CoreHelper;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::test_framework::core::search::check_hits::CheckHits;
use rand::{Rng, RngExt};
use std::fmt::{Display, Formatter};
use std::hash::Hash;

/// Helpers for checking query behavior.
pub struct QueryUtils;
impl QueryUtils {
  pub fn check_from_query(q: &Query) {
    Self::check_equal(q, q);
  }
  /// Various query sanity checks on a searcher, some checks are only done for
  /// instances of `IndexSearcher`.
  ///
  /// # See also
  ///
  /// - [`Self::check`]
  /// - [`Self::check_first_skip_to`]
  /// - [`Self::check_skip_to`]
  /// - [`Self::check_explanations`]
  /// - [`Self::check_equal`]
  /// - [`CheckHits::check_matches`]
  pub fn check_from_searcher<T, IRC, R, SIM>(
    random: &mut R,
    q1: T,
    s: &IndexSearcher<IRC, SIM>,
  ) -> Result<()>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    R: Rng + ?Sized,
    IRC: IndexReaderContext + 'static + Sync + 'static,
    IRC::LeafReader: Clone + Sync,
    T: Into<Query>,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    Self::check_from_searcher_with_wrap(random, q1, s, true)
  }

  pub fn check_from_searcher_with_wrap<T, IRC, R, SIM>(
    random: &mut R,
    q: T,
    s: &IndexSearcher<IRC, SIM>,
    wrap: bool,
  ) -> Result<()>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    R: Rng + ?Sized,
    IRC: IndexReaderContext + 'static + Sync + 'static,
    IRC::LeafReader: Clone + Sync,
    T: Into<Query>,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    let q = q.into();
    Self::check_from_query(&q);
    Self::check_first_skip_to(q.clone(), s)?;
    Self::check_skip_to(q.clone(), s)?;
    Self::check_bulk_scorer_skip_to(random, q.clone(), s)?;
    Self::check_count(q.clone(), s)?;
    if wrap {
      // TODO: Repeat these checks with the reader at each edge and in the middle.
    }
    Self::check_explanations(&q, s)?;
    CheckHits::check_matches(q, s)?;
    Ok(())
  }

  /// Returns the original searcher. Reader wrapping is still pending.
  pub fn wrap_underlying_reader<'a, R, IRC, SIM>(
    _random: &mut R,
    s: &'a IndexSearcher<IRC, SIM>,
    _edge: i32,
  ) -> Result<&'a IndexSearcher<IRC, SIM>>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    R: Rng + ?Sized,
    IRC: IndexReaderContext + 'static,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    // TODO: Wrap the searcher's reader with empty readers, including some
    // containing only deleted documents. A negative edge should put the
    // original reader first, zero in the middle, and a positive edge last.
    // The new searcher must return the same hits and scores.
    // When adding deleted documents, place them after the original reader to preserve its doc
    // IDs.
    Ok(s)
  }

  pub fn check_equal<Q>(q1: &Q, q2: &Q)
  where
    Q: Eq + Hash + PartialEq,
  {
    assert!(q1 == q2);

    let hash1 = CoreHelper::calculate_hash(q1);
    let hash2 = CoreHelper::calculate_hash(q2);
    assert_eq!(hash1, hash2);
  }
  pub fn check_unequal<Q>(q1: &Q, q2: &Q)
  where
    Q: Eq + Hash + PartialEq + std::fmt::Debug,
  {
    assert_ne!(q1, q2);
    assert_ne!(q2, q1);
  }

  /// Checks scores against the complete explanation tree.
  pub fn check_explanations<IRC, SIM>(
    query: &Query,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext + 'static + Sync + 'static,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    CheckHits::check_explanations_with_deep(query, "", searcher, true)
  }

  /// Exercises several orderings of `advance` and `next_doc`, including
  /// alternating pairs. Checks that the collector sees the same IDs and scores.
  pub fn check_skip_to<IRC, SIM>(q: Query, s: &IndexSearcher<IRC, SIM>) -> Result<()>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext + 'static,
    IRC::LeafReader: Clone + Sync,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    let reader_context_array = s.get_leaf_contexts()?;

    let skip_op = 0;
    let next_op = 1;

    let orders: &[&[i32]] = &[
      &[next_op],
      &[skip_op],
      &[skip_op, next_op],
      &[next_op, skip_op],
      &[skip_op, skip_op, next_op, next_op],
      &[next_op, next_op, skip_op, skip_op],
      &[skip_op, skip_op, skip_op, next_op, next_op],
    ];

    for order in orders {
      // TODO: Also verify that the scorer starts at document -1.
      let max_diff: f32 = 1e-5f32;

      let mut collector =
        SimpleCollectorImpl2::new(&q, s, max_diff, order, skip_op, reader_context_array);

      s.search_with_collector(q.clone(), &mut collector)?;

      // Check the final leaf too, since no subsequent reader will trigger the transition check.
      if let Some(last_reader_idx) = collector.last_reader_idx {
        let previous_reader = reader_context_array[last_reader_idx].reader().clone();

        let index_searcher = crate::test_framework::core::util::lucene_test_case::new_searcher_with_reader_and_similarity(previous_reader, s.get_similarity())?;

        let rewritten = index_searcher.rewrite(q.clone())?;
        let weight = index_searcher.create_weight(rewritten, ScoreMode::Complete, 1.0)?;
        let ctx = index_searcher.get_top_reader_context();
        let scorer_opt = weight.scorer(ctx, &index_searcher)?;
        if let Some(mut scorer) = scorer_opt {
          let mut more = false;
          {
            let iterator = &mut scorer;

            let bits = reader_context_array[last_reader_idx]
              .reader()
              .get_live_docs()?;
            let live_docs = bits.as_ref();

            let mut d = iterator.advance(collector.last_doc + 1)?;

            while d != NO_MORE_DOCS {
              if match live_docs {
                None => true,
                Some(b) => b.get(d as usize)?,
              } {
                more = true;
                break;
              }
              d = iterator.next_doc()?;
            }
          }

          assert!(
            !more,
            "query's last doc was {} but advance({}) got to {}",
            collector.last_doc,
            collector.last_doc + 1,
            (scorer).scoring_doc_id()?
          );
        }
      }
    }

    Ok(())
  }

  /// Checks the first advance on a fresh scorer lands on the correct document.
  pub fn check_first_skip_to<IRC, SIM>(q: Query, s: &IndexSearcher<IRC, SIM>) -> Result<()>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext + 'static,
    IRC::LeafReader: Clone + Sync,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    let max_diff: f32 = 1e-3f32;
    let rewritten = s.rewrite(q.clone())?;
    let weight = s.create_weight(rewritten.clone(), ScoreMode::Complete, 1.0)?;
    let mut collector = SimpleCollectorImp::new(weight, max_diff, rewritten.clone(), s);
    s.search_with_collector(q, &mut collector)?;
    // After collection, repeat the exhaustion check for the final leaf.
    if let Some(last_reader_idx) = collector.last_reader_idx {
      let previous_reader = s.get_leaf_contexts()?[last_reader_idx].reader().clone();
      let index_searcher = crate::test_framework::core::util::lucene_test_case::new_searcher_with_reader_and_similarity(previous_reader, s.get_similarity())?;

      let weight = index_searcher.create_weight(rewritten, ScoreMode::Complete, 1.0)?;
      let top = index_searcher.get_top_reader_context();
      let scorer_opt = weight.scorer(top, &index_searcher)?;
      if let Some(mut scorer) = scorer_opt {
        let mut more = false;
        let bits = s.get_leaf_contexts()?[last_reader_idx]
          .reader()
          .get_live_docs()?;
        let live_docs = bits.as_ref();
        {
          let iterator = &mut scorer;
          let mut d = iterator.advance(collector.last_doc + 1)?;
          while d != NO_MORE_DOCS {
            if match live_docs {
              None => true,
              Some(b) => b.get(d as usize)?,
            } {
              more = true;
              break;
            }

            d = iterator.next_doc()?;
          }
        }
        assert!(
          !more,
          "query's last doc was {} but advance({}) got to {}",
          collector.last_doc,
          collector.last_doc + 1,
          (scorer).scoring_doc_id()?
        );
      }
    }

    Ok(())
  }
  /// Checks that the scorer and bulk scorer advance consistently.
  pub fn check_bulk_scorer_skip_to<IRC, R, SIM>(
    r: &mut R,
    query: Query,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<()>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext + 'static,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
    R: Rng + ?Sized,
  {
    let query = searcher.rewrite(query)?;
    let weight = searcher.create_weight(query, ScoreMode::Complete, 1.0)?;

    for ctx in searcher.get_leaf_contexts()? {
      let scorer_supplier = weight.scorer_supplier(ctx, searcher)?;
      // For an index-or-doc-values query, a zero lead cost selects doc values while bulk scoring
      // uses the index. The two paths must agree.
      let mut scorer = if let Some(mut ss) = scorer_supplier {
        Some(ss.get(0, ctx, searcher)?)
      } else {
        None
      };

      let mut bulk_scorer = weight.bulk_scorer(ctx, searcher)?;

      if scorer.is_none() && bulk_scorer.is_none() {
        continue;
      } else if bulk_scorer.is_none() {
        let scorer = scorer.as_mut().unwrap();
        // A scorer can exist even when there are no matches. It must already be exhausted on the
        // first step.
        assert_eq!(scorer.next_doc()?, NO_MORE_DOCS);
        continue;
      }

      let scorer = scorer.as_mut().unwrap();
      let bulk_scorer = bulk_scorer.as_mut().unwrap();

      let mut up_to = 0;

      loop {
        let min = up_to + r.random_range(0..5);
        let v = r.random_bool(0.5);
        let max = min + 1 + r.random_range(if v { 0..10 } else { 0..5000 });

        if (scorer).scoring_doc_id()? < min {
          scorer.advance(min)?;
        }

        let mut collector = LeafCollectorImpl4::new(scorer, min, max);

        let next = bulk_scorer.score(
          &mut collector,
          None::<&crate::core::util::bits::MatchAllBits>,
          min,
          max,
        )?;

        assert!(max <= next);
        assert!(next <= (scorer).scoring_doc_id()?);

        up_to = max;

        if (scorer).scoring_doc_id()? == NO_MORE_DOCS {
          // The bulk scorer must not collect any more hits once the ordinary scorer is exhausted.
          let mut collector = LeafCollectorImpl3;
          bulk_scorer.score(
            &mut collector,
            None::<&crate::core::util::bits::MatchAllBits>,
            up_to,
            NO_MORE_DOCS,
          )?;
          break;
        }
      }
    }

    Ok(())
  }

  /// Compares the stream's count with the number of individually collected hits.
  pub fn check_count<IRC, SIM>(query: Query, searcher: &IndexSearcher<IRC, SIM>) -> Result<()>
  where
    SIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC: IndexReaderContext + 'static,
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    let query = searcher.rewrite(query)?;
    let weight = searcher.create_weight(query, ScoreMode::CompleteNoScores, 1.0)?;

    for ctx in searcher.get_leaf_contexts()? {
      let mut scorer = match weight.bulk_scorer(ctx, searcher)? {
        Some(s) => s,
        None => continue,
      };

      let mut collector = LeafCollectorImpl2::new();
      let bits = ctx.reader().get_live_docs()?;
      let live_docs = bits.as_ref();
      scorer.score(&mut collector, live_docs, 0, NO_MORE_DOCS)?;

      let expected_count = collector.expected_count;
      let doc_id_stream = collector.doc_id_stream;

      // Skip the second search if no document stream was used.
      if !doc_id_stream {
        continue;
      }

      let mut scorer = match weight.bulk_scorer(ctx, searcher)? {
        Some(s) => s,
        None => {
          assert_eq!(0, expected_count);
          continue;
        },
      };

      let mut collector = LeafCollectorImpl::new();
      let bits = ctx.reader().get_live_docs()?;
      let live_docs = bits.as_ref();
      scorer.score(&mut collector, live_docs, 0, NO_MORE_DOCS)?;

      assert_eq!(expected_count, collector.actual_count);
    }

    Ok(())
  }
}

struct LeafCollectorImpl {
  actual_count: i32,
}
impl LeafCollectorImpl {
  fn new() -> Self {
    Self { actual_count: 0 }
  }
}

impl Display for LeafCollectorImpl {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl LeafCollector for LeafCollectorImpl {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, _doc: i32, _scorer: &mut SC) -> Result<()> {
    self.actual_count += 1;
    Ok(())
  }

  fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    stream: &mut DS,
    mut scorer: &mut SC,
  ) -> Result<()> {
    self.actual_count += stream.count(&mut scorer)?;
    Ok(())
  }
}

struct LeafCollectorImpl2 {
  expected_count: i32,
  doc_id_stream: bool,
}

impl LeafCollectorImpl2 {
  fn new() -> Self {
    Self {
      expected_count: 0,
      doc_id_stream: false,
    }
  }
}

impl Display for LeafCollectorImpl2 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl LeafCollector for LeafCollectorImpl2 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, _doc: i32, _scorer: &mut SC) -> Result<()> {
    self.expected_count += 1;
    Ok(())
  }

  fn collect_stream<DS: DocIdStream + ?Sized, SC: Scorable + ?Sized>(
    &mut self,
    stream: &mut DS,
    scorer: &mut SC,
  ) -> Result<()> {
    self.doc_id_stream = true;
    // Count hits individually to get an independent reference for the stream's count method.
    self.default_collect_stream(stream, scorer)
  }
}
struct LeafCollectorImpl3;

impl Display for LeafCollectorImpl3 {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl LeafCollector for LeafCollectorImpl3 {
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, _doc: i32, _scorer: &mut SC) -> Result<()> {
    panic!();
  }
}
struct LeafCollectorImpl4<'a, S> {
  scorer: &'a mut S,
  min: i32,
  max: i32,
}
impl<'a, S> LeafCollectorImpl4<'a, S>
where
  S: Scorer,
{
  fn new(scorer: &'a mut S, min: i32, max: i32) -> Self {
    Self { scorer, min, max }
  }
}

impl<'a, S> Display for LeafCollectorImpl4<'a, S>
where
  S: Scorer,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl<'a, S> LeafCollector for LeafCollectorImpl4<'a, S>
where
  S: Scorer,
{
  type CompetitiveIterator<'view>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'view;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer2: &mut SC) -> Result<()> {
    assert!(doc >= self.min);
    assert!(doc < self.max);

    assert_eq!((self.scorer).scoring_doc_id()?, doc);
    assert!((self.scorer.score()? - scorer2.score()?).abs() <= 0.01);

    self.scorer.next_doc()?;
    Ok(())
  }
}

struct SimpleCollectorImp<
  'a,
  IRC: IndexReaderContext + 'static,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: 'static,
{
  weight: QueryWeight<IRC, SIM>,
  leaf_ptr: usize,
  interval_times32: i64,
  last_doc: i32,
  max_diff: f32,
  rewritten: Query,
  s: &'a IndexSearcher<IRC, SIM>,
  last_reader_idx: Option<usize>,
}
impl<'a, IRC, SIM> SimpleCollectorImp<'a, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone,
{
  fn new(
    weight: QueryWeight<IRC, SIM>,
    max_diff: f32,
    rewritten: Query,
    searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Self
  where
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    Self {
      weight,
      leaf_ptr: 0,
      interval_times32: 32,
      last_doc: -1,
      max_diff,
      rewritten,
      s: searcher,
      last_reader_idx: None,
    }
  }
}
impl<IRC, SIM> Display for SimpleCollectorImp<'_, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl<IRC, SIM> Collector for SimpleCollectorImp<'_, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone + Sync,
  crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
{
  type LeafCollector<'a, IRC1>
    = &'a mut Self
  where
    Self: 'a,
    IRC1: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC1, CSIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC1>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC1, CSIM>,
  ) -> Result<Self::LeafCollector<'a, IRC1>>
  where
    CSIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC1: IndexReaderContext,
    W: Weight<IRC1, CSIM> + ?Sized,
    crate::core::search::index_searcher::IndexSearcher<IRC1, CSIM>: Sync,
  {
    SimpleCollectorImp::do_set_next_reader(self, context)?;
    Ok(self)
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::Complete
  }
}

impl<IRC, SIM> LeafCollector for SimpleCollectorImp<'_, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone + Sync,
  crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
{
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorable: &mut SC) -> Result<()> {
    let score = scorable.score()?;
    let mut i = self.last_doc + 1;
    while i <= doc {
      let ctx = &self.s.get_leaf_contexts()?[self.leaf_ptr];
      let mut supplier = self
        .weight
        .scorer_supplier(ctx, self.s)?
        .ok_or_else(|| LuceneError::illegal_state("scorer supplier is None"))?;

      // Only one document is being checked, so the lead cost is one.
      let mut scorer = supplier.get(1, ctx, self.s)?;

      assert!(
        scorer.advance(i)? != NO_MORE_DOCS,
        "query collected {} but advance({}) says no more docs!",
        doc,
        i
      );

      assert_eq!(
        doc,
        (scorer).scoring_doc_id()?,
        "query collected {} but advance({}) got to {}",
        doc,
        i,
        (scorer).scoring_doc_id()?
      );

      let advance_score = scorer.score()?;

      assert!(
        (advance_score - scorer.score()?).abs() <= self.max_diff,
        "unstable advance({}) score!",
        i
      );

      assert!(
        (score - advance_score).abs() <= self.max_diff,
        "query assigned doc {} a score of <{}> but advance({}) has <{}>!",
        doc,
        score,
        i,
        advance_score
      );

      // Increase the stride as more targets are checked to limit the cost of repeated first
      // advances. Integer division can repeat a target before the stride reaches one.
      let step = self.interval_times32 / 1024;
      self.interval_times32 += 1;
      i += step as i32;
    }

    self.last_doc = doc;
    Ok(())
  }
}

impl<IRC, SIM> SimpleCollector for SimpleCollectorImp<'_, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone + Sync,
  crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
{
  fn do_set_next_reader<LR>(&mut self, _context: &LeafReaderContext<LR>) -> Result<()>
  where
    LR: LeafReader,
  {
    // The previous leaf should have no live matches after its last collected document.
    if let Some(previous_reader_idx) = self.last_reader_idx {
      let lr = self.s.get_leaf_contexts()?[previous_reader_idx]
        .reader()
        .clone();
      let index_searcher = crate::test_framework::core::util::lucene_test_case::new_searcher_with_reader_and_similarity(lr, self.s.get_similarity())?;

      let weight =
        index_searcher.create_weight(self.rewritten.clone(), ScoreMode::Complete, 1.0)?;

      let top = index_searcher.get_top_reader_context();
      let scorer_opt = weight.scorer(top, &index_searcher)?;

      if let Some(mut scorer) = scorer_opt {
        let mut more = false;
        let context_ord = _context.ord;
        let bits = self.s.get_leaf_contexts()?[context_ord]
          .reader()
          .get_live_docs()?;
        let live_docs = bits.as_ref();

        {
          let iterator = &mut scorer;
          let mut d = iterator.advance(self.last_doc + 1)?;

          while d != NO_MORE_DOCS {
            if match live_docs {
              None => true,
              Some(b) => b.get(d as usize)?,
            } {
              more = true;
              break;
            }
            d = iterator.next_doc()?;
          }
        }

        assert!(
          !more,
          "query's last doc was {} but advance({}) got to {}",
          self.last_doc,
          self.last_doc + 1,
          (scorer).scoring_doc_id()?
        );
      }

      self.leaf_ptr += 1;
    }

    self.last_reader_idx = Some(_context.ord);
    self.last_doc = -1;

    Ok(())
  }
}
struct SimpleCollectorImpl2<
  'a,
  IRC: IndexReaderContext + 'static,
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone,
{
  scorer: Option<Box<dyn TestScorer>>,
  leaf_ptr: usize,

  q: &'a Query,
  s: &'a IndexSearcher<IRC, SIM>,
  max_diff: f32,

  order: &'a [i32],
  opidx: usize,
  skip_op: i32,

  reader_context_array: &'a [LeafReaderContext<IRCLeafReader<IRC>>],

  last_reader_idx: Option<usize>,
  last_doc: i32,
}

impl<'a, IRC, SIM> SimpleCollectorImpl2<'a, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone,
{
  fn new(
    q: &'a Query,
    s: &'a IndexSearcher<IRC, SIM>,
    max_diff: f32,
    order: &'a [i32],
    skip_op: i32,
    reader_context_array: &'a [LeafReaderContext<IRCLeafReader<IRC>>],
  ) -> Self
  where
    crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
  {
    Self {
      scorer: None,
      leaf_ptr: 0,
      q,
      s,
      max_diff,
      order,
      opidx: 0,
      skip_op,
      reader_context_array,
      last_reader_idx: None,
      last_doc: -1,
    }
  }
}

impl<IRC, SIM> Display for SimpleCollectorImpl2<'_, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl<IRC, SIM> Collector for SimpleCollectorImpl2<'_, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone + Sync,
  crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
{
  type LeafCollector<'a, IRC1>
    = &'a mut Self
  where
    Self: 'a,
    IRC1: IndexReaderContext + 'a;

  fn get_leaf_collector<'a, W, IRC1, CSIM>(
    &'a mut self,
    context: &LeafReaderContext<IRCLeafReader<IRC1>>,
    _weight: Option<&W>,
    _searcher: &IndexSearcher<IRC1, CSIM>,
  ) -> Result<Self::LeafCollector<'a, IRC1>>
  where
    CSIM: crate::core::search::similarities_impl::similarities::Similarity,
    IRC1: IndexReaderContext,
    W: Weight<IRC1, CSIM> + ?Sized,
    crate::core::search::index_searcher::IndexSearcher<IRC1, CSIM>: Sync,
  {
    self.do_set_next_reader(context)?;
    Ok(self)
  }

  fn score_mode(&self) -> ScoreMode {
    ScoreMode::Complete
  }
}

impl<IRC, SIM> LeafCollector for SimpleCollectorImpl2<'_, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone + Sync,
  crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
{
  type CompetitiveIterator<'a>
    = crate::core::search::doc_id_set_iterator::EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, sc: &mut SC) -> Result<()> {
    let score = sc.score()?;

    self.last_doc = doc;

    if self.scorer.is_none() {
      let rewritten = self.s.rewrite(self.q.clone())?;
      let w = self.s.create_weight(rewritten, ScoreMode::Complete, 1.0)?;
      let ctx = &self.reader_context_array[self.leaf_ptr];

      let scorer = w.scorer(ctx, self.s)?.unwrap();
      self.scorer = Some(Box::new(scorer));
    }

    let op = self.order[self.opidx % self.order.len()];
    self.opidx += 1;

    let more = if op == self.skip_op {
      let doc_id = (self.scorer.as_mut().unwrap()).scoring_doc_id()?;
      self.scorer.as_mut().unwrap().advance(doc_id + 1)? != NO_MORE_DOCS
    } else {
      self.scorer.as_mut().unwrap().next_doc()? != NO_MORE_DOCS
    };
    let scorer = self.scorer.as_mut().unwrap();
    let scorer_doc = (scorer).scoring_doc_id()?;
    let scorer_score = scorer.score()?;
    let scorer_score2 = scorer.score()?;

    let score_diff = (score - scorer_score).abs();
    let scorer_diff = (scorer_score2 - scorer_score).abs();

    assert!(more);
    assert_eq!(scorer_doc, doc);
    assert!(score_diff <= self.max_diff);
    assert!(scorer_diff <= self.max_diff);

    Ok(())
  }
}

impl<IRC, SIM> SimpleCollector for SimpleCollectorImpl2<'_, IRC, SIM>
where
  SIM: crate::core::search::similarities_impl::similarities::Similarity,
  IRC: IndexReaderContext + 'static,
  IRC::LeafReader: Clone + Sync,
  crate::core::search::index_searcher::IndexSearcher<IRC, SIM>: Sync,
{
  fn do_set_next_reader<LR>(&mut self, context: &LeafReaderContext<LR>) -> Result<()>
  where
    LR: LeafReader,
  {
    // Before switching leaves, advance past the previous leaf's last hit and check for any
    // remaining live matches.
    if let Some(previous_reader_idx) = self.last_reader_idx {
      let lr = self.s.get_leaf_contexts()?[previous_reader_idx]
        .reader()
        .clone();

      let index_searcher = crate::test_framework::core::util::lucene_test_case::new_searcher_with_reader_and_similarity(lr, self.s.get_similarity())?;

      let rewritten = index_searcher.rewrite(self.q.clone())?;
      let weight = index_searcher.create_weight(rewritten, ScoreMode::Complete, 1.0)?;

      let ctx = index_searcher.get_top_reader_context();
      let scorer_opt = weight.scorer(ctx, &index_searcher)?;

      if let Some(mut scorer) = scorer_opt {
        let mut more = false;
        {
          let iterator = &mut scorer;

          let context_ord = context.ord;
          let bits = self.s.get_leaf_contexts()?[context_ord]
            .reader()
            .get_live_docs()?;
          let live_docs = bits.as_ref();

          let mut d = iterator.advance(self.last_doc + 1)?;

          while d != NO_MORE_DOCS {
            if match live_docs {
              None => true,
              Some(b) => b.get(d as usize)?,
            } {
              more = true;
              break;
            }
            d = iterator.next_doc()?;
          }
        }

        assert!(
          !more,
          "query's last doc was {} but advance({}) got to {}",
          self.last_doc,
          self.last_doc + 1,
          (scorer).scoring_doc_id()?
        );
      }

      self.leaf_ptr += 1;
    }

    self.last_reader_idx = Some(context.ord);

    assert!(self.reader_context_array[self.leaf_ptr].base().identity == context.base().identity);
    self.scorer = None;
    self.last_doc = -1;

    Ok(())
  }
}

use crate::core::search::scorer_supplier::ScorerSupplier;
