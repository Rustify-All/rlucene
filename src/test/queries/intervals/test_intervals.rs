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

use crate::core::analysis::standard::standard_analyzer::StandardAnalyzer;
use crate::core::document::document::Document;
use crate::core::document::field::{Field, Store};
use crate::core::document::field_type::FieldType;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::document::text_field::TYPE_STORED;
use crate::core::index::directory_reader;
use crate::core::index::doc_values::DocValues;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::index_searcher;
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::search::query::{Query, QueryRef};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::term_query::TermQuery;
use crate::core::store::directory::DirEnum;
use crate::core::util::automation::{
  compiled_automaton::CompiledAutomaton, operations::Operations, reg_exp::RegExp,
};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use crate::queries::intervals::{
  IntervalIterator, Intervals, IntervalsSource, IntervalsSourceEnum, NO_MORE_INTERVALS,
};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, random,
};
use crate::test_framework::core::util::{DefaultIndexSearchCR, DefaultLRReader};
use rand::RngExt;
use rand::seq::SliceRandom;
use std::borrow::Borrow;
use std::collections::HashSet;
use std::sync::Arc;

//   0         1         2         3         4         5         6         7         8         9
//
// 012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
const FIELD1_DOCS: [&str; 7] = [
  "Nothing of interest to anyone here",
  "Pease porridge hot, pease porridge cold, pease porridge in the pot nine days old.  Some like it hot, some like it cold, some like it in the pot nine days old",
  "Pease porridge cold, pease porridge hot, pease porridge in the pot twelve days old.  Some like it cold, some like it hot, some like it in the fraggle",
  "Nor here, nowt hot going on in pease this one",
  "Pease porridge hot, pease porridge cold, pease porridge in the pot nine years old.  Some like it hot, some like it twelve",
  "Porridge is great",
  "",
];

//   0         1         2         3         4         5         6         7         8         9
//
// 012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789
const FIELD2_DOCS: [&str; 7] = [
  "In Xanadu did Kubla Khan a stately pleasure dome decree",
  "Where Alph the sacred river ran through caverns measureless to man",
  "a b a c b a b c",
  "So thrice five miles of fertile ground",
  "Pease hot porridge porridge",
  "w1 w2 w3 w4 w1 w6 w3 w8 w4 w7 w1 w6",
  "the quick brown fox jumps over the lazy dog",
];

struct TestIntervals {
  directory: Arc<DirEnum>,
  searcher: DefaultIndexSearchCR,
}

impl TestIntervals {
  // Rust's test harness has no class teardown hook. Scope the Java fixture to
  // one test so filtered runs also close their reader and directory.
  fn setup_index() -> Result<Self> {
    let analyzer = StandardAnalyzer::new();
    let mut field_type = FieldType::from_ref(&*TYPE_STORED)?;
    field_type.set_index_options(IndexOptions::DocsAndFreqsAndPositionsAndOffsets)?;

    let mut rng = random();
    let directory = new_directory_shared(&mut rng)?;
    let mut config = new_index_writer_config_with_analyzer(&mut rng, analyzer)?;
    config.set_merge_policy(new_log_merge_policy(&mut rng)?);
    let writer = RandomIndexWriter::with_config(&mut rng, directory.clone(), config);
    for i in 0..FIELD1_DOCS.len() {
      let mut doc = Document::new();
      doc.add(Field::from_string(
        "field1",
        FIELD1_DOCS[i],
        field_type.clone(),
      )?);
      doc.add(Field::from_string(
        "field2",
        FIELD2_DOCS[i],
        field_type.clone(),
      )?);
      doc.add(StringField::from_string("id", i.to_string(), Store::No)?);
      doc.add(NumericDocValuesField::new("id", i as i64));
      writer.add_document(&mut rng, doc)?;
    }
    writer.close(&mut rng)?;
    let searcher = index_searcher::from_reader(directory_reader::open(directory.clone())?)?;
    Ok(Self {
      directory,
      searcher,
    })
  }

  fn teardown_index(self) -> Result<()> {
    // IndexReader uses its own close method, outside the CloseableRef trait.
    IOUtils::use_or_suppress_result(
      self.searcher.get_index_reader().close(),
      self.directory.close(),
    )
  }

  /// Each document has an array of (start, end) pairs for its expected intervals.
  fn check_intervals<S: IntervalsSource + std::fmt::Display>(
    &self,
    source: &S,
    field: &str,
    expected_match_count: i32,
    expected_intervals: &[&[i32]],
  ) -> Result<()> {
    let mut matched_docs = 0;
    for ctx in self.searcher.get_leaf_contexts()? {
      assert!(source.intervals(&format!("{field}fake"), ctx)?.is_none());
      let mut ids = DocValues::get_numeric(ctx.reader(), "id")?;
      let Some(mut intervals) = source.intervals(field, ctx)? else {
        continue;
      };
      for doc in 0..ctx.reader().max_doc()? {
        ids.advance(doc)?;
        let mut mi = source.matches(field, ctx, doc)?;
        let id = ids.long_value()? as usize;
        if intervals.doc_id() == doc || (intervals.doc_id() < doc && intervals.advance(doc)? == doc)
        {
          let mut i = 0;
          assert_eq!(-1, intervals.start()?);
          assert_eq!(-1, intervals.end()?);
          loop {
            let pos = intervals.next_interval()?;
            if pos == NO_MORE_INTERVALS {
              break;
            }
            assert!(
              i < expected_intervals[id].len(),
              "Unexpected match in doc {id}: {source}"
            );
            assert_eq!(
              expected_intervals[id][i], pos,
              "{source}: wrong start value in doc {id}"
            );
            assert_eq!(
              expected_intervals[id][i],
              intervals.start()?,
              "start() != pos returned from nextInterval()"
            );
            assert_eq!(
              expected_intervals[id][i + 1],
              intervals.end()?,
              "Wrong end value in doc {id}"
            );
            i += 2;
            let m = mi.as_mut().expect("matches for interval");
            assert!(m.next()?);
            assert_eq!(
              intervals.start()?,
              m.start_position()?,
              "{source}: wrong start value in match in doc {id}"
            );
            assert_eq!(
              intervals.end()?,
              m.end_position()?,
              "{source}: wrong end value in match in doc {id}"
            );
          }
          assert_eq!(
            expected_intervals[id].len(),
            i,
            "{source}: wrong number of endpoints in doc {id}"
          );
          assert_eq!(NO_MORE_INTERVALS, intervals.start()?);
          assert_eq!(NO_MORE_INTERVALS, intervals.end()?);
          if i > 0 {
            matched_docs += 1;
            assert!(!mi.as_mut().expect("matches").next()?);
          } else {
            assert!(mi.is_none(), "Expected null matches iterator on doc {id}");
          }
        } else {
          // Assume empty matches if the expected array of IDs is shorter
          // than the number of docs.
          if expected_intervals.len() > id {
            assert_eq!(0, expected_intervals[id].len());
          }
          assert!(mi.is_none());
        }
      }
    }
    assert_eq!(expected_match_count, matched_docs);
    Ok(())
  }
}

fn check_visits<S: IntervalsSource>(
  source: &S,
  expected_visit_count: usize,
  expected_terms: &[&str],
) -> Result<()> {
  #[derive(Default)]
  struct Visits {
    actual_terms: HashSet<String>,
    visited_sources: usize,
  }
  // Keep dispatching get_sub_visitor through the same visitor at every depth,
  // as Java's default implementation returns this for positive clauses.
  struct Visitor<'a>(Option<&'a mut Visits>);
  impl QueryVisitor for Visitor<'_> {
    type SubVisitor<'a>
      = Visitor<'a>
    where
      Self: 'a;
    fn consume_terms<T: Borrow<Term>>(&mut self, _query: QueryRef<'_>, terms: &[T]) -> Result<()> {
      if let Some(visits) = &mut self.0 {
        visits.visited_sources += 1;
        for term in terms {
          visits
            .actual_terms
            .insert(term.borrow().text()?.into_owned());
        }
      }
      Ok(())
    }
    fn visit_leaf(&mut self, _query: QueryRef<'_>) -> Result<()> {
      if let Some(visits) = &mut self.0 {
        visits.visited_sources += 1;
      }
      Ok(())
    }
    fn get_sub_visitor<'a>(
      &'a mut self,
      occur: Occur,
      _parent: QueryRef<'_>,
    ) -> Self::SubVisitor<'a> {
      if let Some(visits) = &mut self.0 {
        visits.visited_sources += 1;
      }
      Visitor(self.0.as_deref_mut().filter(|_| occur != Occur::MustNot))
    }
  }
  let mut visitor = Visits::default();
  source.visit("field", &mut Visitor(Some(&mut visitor)))?;
  let mut expected_set = expected_terms.iter().copied().collect::<HashSet<_>>();
  expected_set.retain(|term| !visitor.actual_terms.contains(*term));
  for term in expected_terms {
    visitor.actual_terms.remove(*term);
  }
  assert_eq!(expected_visit_count, visitor.visited_sources);
  assert!(
    visitor.actual_terms.is_empty(),
    "Unexpected terms collected: {:?}",
    visitor.actual_terms
  );
  assert!(
    expected_set.is_empty(),
    "Missing expected terms: {expected_set:?}"
  );
  Ok(())
}

impl TestIntervals {
  fn get_matches<S: IntervalsSource>(
    &self,
    source: &S,
    doc: i32,
    field: &str,
  ) -> Result<Option<S::Matches<DefaultLRReader>>> {
    let leaves = self.searcher.get_leaf_contexts()?;
    let ord = ReaderUtil::sub_index_with_leaves(doc, leaves);
    let ctx = &leaves[ord];
    source.matches(field, ctx, doc - ctx.doc_base as i32)
  }
}

fn assert_match(
  mi: &mut impl MatchesIterator,
  start: i32,
  end: i32,
  start_offset: i32,
  end_offset: i32,
) -> Result<()> {
  assert!(mi.next()?);
  assert_eq!(start, mi.start_position()?, "Start position");
  assert_eq!(end, mi.end_position()?, "End position");
  assert_eq!(start_offset, mi.start_offset()?, "Start offset");
  assert_eq!(end_offset, mi.end_offset()?, "End offset");
  Ok(())
}

impl TestIntervals {
  fn assert_gaps<S: IntervalsSource + std::fmt::Display>(
    &self,
    source: &S,
    doc: i32,
    field: &str,
    expected_gaps: &[i32],
  ) -> Result<()> {
    let leaves = self.searcher.get_leaf_contexts()?;
    let ord = ReaderUtil::sub_index_with_leaves(doc, leaves);
    let ctx = &leaves[ord];
    let mut it = source.intervals(field, ctx)?.expect("intervals");
    let doc = doc - ctx.doc_base as i32;
    assert_eq!(doc, it.advance(doc)?);
    for &expected_gap in expected_gaps {
      assert_ne!(
        NO_MORE_INTERVALS,
        it.next_interval()?,
        "Unexpected interval {source}"
      );
      assert_eq!(expected_gap, it.gaps()?);
    }
    Ok(())
  }
}
#[test]
fn test_intervals_on_field_with_no_positions() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let e = Intervals::term("wibble")
    .intervals("id", &test.searcher.get_leaf_contexts()?[0])
    .err()
    .expect("missing positions");
  let LuceneErrorKind::IllegalArgument(e) = e.kind() else {
    panic!("{e}")
  };
  assert_eq!(
    "Cannot create an IntervalIterator over field id because it has no indexed positions",
    e.message
  );
  test.teardown_index()
}

#[test]
fn test_extends() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::extend(Intervals::term("fox"), 1, 2);
  test.check_intervals(
    &source,
    "field2",
    1,
    &[&[], &[], &[], &[], &[], &[], &[2, 5]],
  )?;
  let mut mi = test
    .get_matches(&source, 6, "field2")?
    .expect("expected mi");

  // LUCENE-10229: we can't report offsets for the "extended" position range because this
  // information
  // is not available from term positions index alone. Report the truth (-1 - not available).
  assert_match(&mut mi, 2, 5, -1, -1)?;
  test.teardown_index()
}

#[test]
fn test_term_query_intervals() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::term("porridge");
  test.check_intervals(
    &source,
    "field1",
    4,
    &[
      &[],
      &[1, 1, 4, 4, 7, 7],
      &[1, 1, 4, 4, 7, 7],
      &[],
      &[1, 1, 4, 4, 7, 7],
      &[0, 0],
    ],
  )?;
  assert!(test.get_matches(&source, 0, "field1")?.is_none());
  assert!(test.get_matches(&source, 2, "no_such_field")?.is_none());
  let mut mi = test
    .get_matches(&source, 2, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 1, 1, 6, 14)?;
  let porridge = Query::from(TermQuery::new(Term::from_text("field1", "porridge")));
  assert_eq!(porridge, *mi.get_query()?.as_ref());
  assert_match(&mut mi, 4, 4, 27, 35)?;
  assert_eq!(porridge, *mi.get_query()?.as_ref());
  assert_match(&mut mi, 7, 7, 47, 55)?;
  assert_eq!(porridge, *mi.get_query()?.as_ref());
  assert!(!mi.next()?);

  assert_eq!(1, source.min_extent());

  check_visits(&source, 1, &["porridge"])?;
  test.teardown_index()
}

#[test]
fn test_ordered_near_intervals() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::ordered([Intervals::term("pease"), Intervals::term("hot")])?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[
      &[],
      &[0, 2, 6, 17],
      &[3, 5, 6, 21],
      &[],
      &[0, 2, 6, 17],
      &[],
    ],
  )?;
  assert!(test.get_matches(&source, 3, "field1")?.is_none());
  let mut mi = test
    .get_matches(&source, 4, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 2, 0, 18)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 0, 0, 0, 5)?;
  assert_match(&mut sub, 2, 2, 15, 18)?;
  assert!(!sub.next()?);
  assert_match(&mut mi, 6, 17, 41, 100)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 6, 6, 41, 46)?;
  assert_match(&mut sub, 17, 17, 97, 100)?;
  assert!(!sub.next()?);
  assert!(!mi.next()?);

  assert_eq!(2, source.min_extent());

  check_visits(&source, 3, &["pease", "hot"])?;
  test.teardown_index()
}

#[test]
fn test_ordered_near_with_duplicates() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::ordered([
    Intervals::term("pease"),
    Intervals::term("pease"),
    Intervals::term("porridge"),
  ])?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[0, 4, 3, 7], &[0, 4, 3, 7], &[], &[0, 4, 3, 7], &[]],
  )?;
  test.assert_gaps(&source, 1, "field1", &[2, 2])?;

  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 4, 0, 34)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 0, 0, 0, 5)?;
  assert_match(&mut sub, 3, 3, 20, 25)?;
  assert_match(&mut sub, 4, 4, 26, 34)?;
  assert_match(&mut mi, 3, 7, 20, 55)?;
  assert!(!mi.next()?);
  test.teardown_index()
}

#[test]
fn test_phrase_intervals() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::phrase_terms(["pease", "porridge"])?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[
      &[],
      &[0, 1, 3, 4, 6, 7],
      &[0, 1, 3, 4, 6, 7],
      &[],
      &[0, 1, 3, 4, 6, 7],
      &[],
    ],
  )?;
  assert!(test.get_matches(&source, 0, "field1")?.is_none());
  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 1, 0, 14)?;
  assert_match(&mut mi, 3, 4, 20, 34)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 3, 3, 20, 25)?;
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "pease"))),
    *sub.get_query()?.as_ref()
  );
  assert_match(&mut sub, 4, 4, 26, 34)?;
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "porridge"))),
    *sub.get_query()?.as_ref()
  );
  assert!(!sub.next()?);

  assert_match(&mut mi, 6, 7, 41, 55)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert!(sub.next()?);
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "pease"))),
    *sub.get_query()?.as_ref()
  );
  assert!(sub.next()?);
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "porridge"))),
    *sub.get_query()?.as_ref()
  );
  assert!(!sub.next()?);

  assert_eq!(2, source.min_extent());

  check_visits(&source, 3, &["pease", "porridge"])?;
  test.teardown_index()
}

#[test]
fn test_unordered_near_intervals() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::unordered([Intervals::term("pease"), Intervals::term("hot")]);
  test.check_intervals(
    &source,
    "field1",
    4,
    &[
      &[],
      &[0, 2, 2, 3, 6, 17],
      &[3, 5, 5, 6, 6, 21],
      &[3, 7],
      &[0, 2, 2, 3, 6, 17],
      &[],
    ],
  )?;
  assert!(test.get_matches(&source, 0, "field1")?.is_none());
  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 2, 0, 18)?;
  assert_match(&mut mi, 2, 3, 15, 25)?;
  assert_match(&mut mi, 6, 17, 41, 99)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 6, 6, 41, 46)?;
  assert_match(&mut sub, 17, 17, 96, 99)?;
  assert!(!sub.next()?);
  assert!(!mi.next()?);

  test.assert_gaps(&source, 1, "field1", &[1, 0, 10])?;

  assert_eq!(2, source.min_extent());

  check_visits(&source, 3, &["pease", "hot"])?;
  test.teardown_index()
}

#[test]
fn test_unordered_with_repeats() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::unordered([
    Intervals::term("pease"),
    Intervals::term("pease"),
    Intervals::term("hot"),
  ]);
  test.check_intervals(
    &source,
    "field1",
    3,
    &[
      &[],
      &[0, 3, 2, 6, 3, 17],
      &[0, 5, 3, 6],
      &[],
      &[0, 3, 2, 6, 3, 17],
      &[],
    ],
  )?;
  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 3, 0, 25)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 0, 0, 0, 5)?;
  assert_match(&mut sub, 2, 2, 15, 18)?;
  assert_match(&mut sub, 3, 3, 20, 25)?;
  test.teardown_index()
}

#[test]
fn test_unordered_with_repeats_and_max_gaps() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::maxgaps(
    2,
    Intervals::unordered([
      Intervals::term("pease"),
      Intervals::term("pease"),
      Intervals::term("hot"),
    ]),
  )?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[0, 3, 2, 6], &[3, 6], &[], &[0, 3, 2, 6], &[]],
  )?;
  test.teardown_index()
}

#[test]
fn test_interval_disjunction_to_string_stability() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  // Sanity check that the subclauses of a disjunction are presented in sorted
  // order via toString(). The exact order is irrelevant, but stability makes
  // the output more useful for external comparisons across runs.
  let mut rng = random();
  let size = rng.random_range(0..22u8) + 4; // ensure a reasonably large minimum number of clauses
  let mut terms = (0..size)
    .map(|i| char::from(b'a' + i).to_string())
    .collect::<Vec<_>>();
  let expected = format!("or({})", terms.join(","));

  // Shuffling should not matter in Java because the disjunction subSources
  // are destined for a HashMap and will be reordered anyway. It might matter
  // if the internal implementation of DisjunctionIntervalsSource changes.
  terms.shuffle(&mut rng);
  let source = Intervals::or(terms.into_iter().map(Intervals::term));
  assert_eq!(expected, source.to_string());
  test.teardown_index()
}

#[test]
fn test_interval_disjunction() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::or([
    Intervals::term("pease"),
    Intervals::term("hot"),
    Intervals::term("notMatching"),
  ]);
  test.check_intervals(
    &source,
    "field1",
    4,
    &[
      &[],
      &[0, 0, 2, 2, 3, 3, 6, 6, 17, 17],
      &[0, 0, 3, 3, 5, 5, 6, 6, 21, 21],
      &[3, 3, 7, 7],
      &[0, 0, 2, 2, 3, 3, 6, 6, 17, 17],
      &[],
    ],
  )?;
  assert!(test.get_matches(&source, 0, "field1")?.is_none());
  let mut mi = test
    .get_matches(&source, 3, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 3, 3, 15, 18)?;
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "hot"))),
    *mi.get_query()?.as_ref()
  );
  assert!(mi.get_sub_matches()?.is_none());
  assert_match(&mut mi, 7, 7, 31, 36)?;
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "pease"))),
    *mi.get_query()?.as_ref()
  );
  assert!(mi.get_sub_matches()?.is_none());
  assert!(!mi.next()?);

  assert_eq!(1, source.min_extent());

  check_visits(&source, 4, &["pease", "hot", "notMatching"])?;
  test.teardown_index()
}

#[test]
fn test_combination_disjunction() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::ordered([
    Intervals::or([Intervals::term("alph"), Intervals::term("sacred")]),
    Intervals::term("measureless").into(),
  ])?;
  test.check_intervals(&source, "field2", 1, &[&[], &[3, 8], &[], &[], &[], &[]])?;
  assert_eq!(2, source.min_extent());

  check_visits(&source, 5, &["alph", "sacred", "measureless"])?;
  test.teardown_index()
}

#[test]
fn test_nesting() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::unordered([
    Intervals::term("pease").into(),
    Intervals::term("porridge").into(),
    Intervals::or([Intervals::term("hot"), Intervals::term("cold")]),
  ]);
  test.check_intervals(
    &source,
    "field1",
    3,
    &[
      &[],
      &[0, 2, 1, 3, 2, 4, 3, 5, 4, 6, 5, 7, 6, 17],
      &[0, 2, 1, 3, 2, 4, 3, 5, 4, 6, 5, 7, 6, 17],
      &[],
      &[0, 2, 1, 3, 2, 4, 3, 5, 4, 6, 5, 7, 6, 17],
      &[],
    ],
  )?;
  assert_eq!(3, source.min_extent());

  assert!(test.get_matches(&source, 0, "field1")?.is_none());
  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 2, 0, 18)?;
  assert_match(&mut mi, 1, 3, 6, 25)?;
  assert_match(&mut mi, 2, 4, 15, 34)?;
  assert_match(&mut mi, 3, 5, 20, 39)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 3, 3, 20, 25)?;
  assert_match(&mut sub, 4, 4, 26, 34)?;
  assert_match(&mut sub, 5, 5, 35, 39)?;
  assert!(!sub.next()?);
  assert_match(&mut mi, 4, 6, 26, 46)?;
  assert_match(&mut mi, 5, 7, 35, 55)?;
  assert_match(&mut mi, 6, 17, 41, 99)?;
  assert!(!mi.next()?);

  test.assert_gaps(&source, 1, "field1", &[0, 0, 0, 0, 0, 0, 9])?;
  test.teardown_index()
}

#[test]
fn test_offset_intervals() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::unordered([
    Intervals::term("pease").into(),
    Intervals::term("porridge").into(),
    Intervals::or([Intervals::term("hot"), Intervals::term("cold")]),
  ]);

  let before = IntervalsSourceEnum::Offset(Box::new(source.clone()), true);
  test.check_intervals(
    &before,
    "field1",
    3,
    &[
      &[],
      &[0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5],
      &[0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5],
      &[],
      &[0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5],
      &[],
    ],
  )?;

  let after = IntervalsSourceEnum::Offset(Box::new(source), false);
  test.check_intervals(
    &after,
    "field1",
    3,
    &[
      &[],
      &[3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 18, 18],
      &[3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 18, 18],
      &[],
      &[3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 18, 18],
      &[],
    ],
  )?;

  check_visits(&before, 7, &["pease", "porridge", "hot", "cold"])?;
  test.teardown_index()
}

#[test]
fn test_nesting2() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::unordered([
    Intervals::ordered([
      Intervals::term("like"),
      Intervals::term("it"),
      Intervals::term("cold"),
    ])?,
    Intervals::term("pease").into(),
  ]);
  test.check_intervals(
    &source,
    "field1",
    2,
    &[&[], &[6, 21], &[6, 17], &[], &[], &[]],
  )?;
  assert!(test.get_matches(&source, 0, "field1")?.is_none());
  let mut it = test
    .get_matches(&source, 1, "field1")?
    .expect("expected it");
  assert_match(&mut it, 6, 21, 41, 118)?;
  let mut sub = it.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 6, 6, 41, 46)?;
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "pease"))),
    *sub.get_query()?.as_ref()
  );
  assert_match(&mut sub, 19, 19, 106, 110)?;
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "like"))),
    *sub.get_query()?.as_ref()
  );
  assert_match(&mut sub, 20, 20, 111, 113)?;
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "it"))),
    *sub.get_query()?.as_ref()
  );
  assert_match(&mut sub, 21, 21, 114, 118)?;
  assert_eq!(
    Query::from(TermQuery::new(Term::from_text("field1", "cold"))),
    *sub.get_query()?.as_ref()
  );
  assert!(!sub.next()?);
  assert!(!it.next()?);
  assert_eq!(4, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_interleaved_ordered() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::ordered([
    Intervals::term("a"),
    Intervals::term("b"),
    Intervals::term("c"),
  ])?;
  test.check_intervals(
    &source,
    "field2",
    1,
    &[&[], &[], &[0, 3, 5, 7], &[], &[], &[]],
  )?;
  test.assert_gaps(&source, 2, "field2", &[1, 0])?;
  test.teardown_index()
}

#[test]
fn test_unordered_distinct() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  test.check_intervals(
    &Intervals::unordered_no_overlaps(Intervals::term("pease"), Intervals::term("pease"))?,
    "field1",
    3,
    &[&[], &[0, 3, 3, 6], &[0, 3, 3, 6], &[], &[0, 3, 3, 6], &[]],
  )?;
  test.check_intervals(
    &Intervals::unordered_no_overlaps(
      Intervals::unordered([
        Intervals::term("pease"),
        Intervals::term("porridge"),
        Intervals::term("hot"),
      ]),
      Intervals::term("porridge"),
    )?,
    "field1",
    3,
    &[
      &[],
      &[1, 4, 2, 7, 4, 17],
      &[1, 5, 4, 7],
      &[],
      &[1, 4, 2, 7, 4, 17],
      &[],
    ],
  )?;
  test.check_intervals(
    &Intervals::unordered_no_overlaps(
      Intervals::unordered([
        Intervals::term("pease"),
        Intervals::term("porridge"),
        Intervals::term("hot"),
      ]),
      Intervals::term("porridge"),
    )?,
    "field2",
    1,
    &[&[], &[], &[], &[], &[0, 3], &[]],
  )?;
  let source = Intervals::unordered_no_overlaps(
    Intervals::term("porridge"),
    Intervals::unordered([Intervals::term("pease"), Intervals::term("porridge")]),
  )?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[1, 4, 4, 7], &[1, 4, 4, 7], &[], &[1, 4, 4, 7], &[]],
  )?;
  // automatic rewrites mean that we end up with 11 sources to visit
  check_visits(&source, 11, &["porridge", "pease"])?;
  test.teardown_index()
}

#[test]
fn test_contained_by() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::contained_by(
    Intervals::term("porridge"),
    Intervals::ordered([Intervals::term("pease"), Intervals::term("cold")])?,
  )?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[4, 4, 7, 7], &[1, 1, 7, 7], &[], &[4, 4], &[]],
  )?;
  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 4, 4, 26, 34)?;
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 4, 4, 26, 34)?;
  assert!(!subs.next()?);
  assert_match(&mut mi, 7, 7, 47, 55)?;
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 7, 7, 47, 55)?;
  assert!(!subs.next()?);
  assert!(!mi.next()?);
  assert_eq!(1, source.min_extent());

  check_visits(&source, 5, &["porridge", "pease", "cold"])?;
  test.teardown_index()
}

#[test]
fn test_containing() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::containing(
    Intervals::ordered([Intervals::term("pease"), Intervals::term("cold")])?,
    Intervals::term("porridge"),
  )?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[3, 5, 6, 21], &[0, 2, 6, 17], &[], &[3, 5], &[]],
  )?;
  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 3, 5, 20, 39)?;
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 3, 3, 20, 25)?;
  assert_match(&mut subs, 4, 4, 26, 34)?;
  assert_match(&mut subs, 5, 5, 35, 39)?;
  assert!(!subs.next()?);
  assert_match(&mut mi, 6, 21, 41, 118)?;
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 6, 6, 41, 46)?;
  assert_match(&mut subs, 7, 7, 47, 55)?;
  assert_match(&mut subs, 21, 21, 114, 118)?;
  assert!(!subs.next()?);
  assert!(!mi.next()?);
  assert_eq!(2, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_not_containing() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::not_containing(
    Intervals::ordered([Intervals::term("porridge"), Intervals::term("pease")])?,
    Intervals::term("hot"),
  )?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[4, 6], &[1, 3], &[], &[4, 6], &[]],
  )?;
  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 4, 6, 26, 46)?;
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 4, 4, 26, 34)?;
  assert_match(&mut subs, 6, 6, 41, 46)?;
  assert!(!subs.next()?);
  assert!(!mi.next()?);
  assert_eq!(2, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_max_gaps() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::maxgaps(
    1,
    Intervals::unordered([
      Intervals::term("w1"),
      Intervals::term("w3"),
      Intervals::term("w4"),
    ]),
  )?;
  test.check_intervals(
    &source,
    "field2",
    1,
    &[&[], &[], &[], &[], &[], &[0, 3, 2, 4, 3, 6]],
  )?;

  let mut mi = test
    .get_matches(&source, 5, "field2")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 3, 0, 11)?;

  assert_eq!(3, source.min_extent());
  let same = &source;
  assert_eq!(&source, same);
  assert_eq!(
    source,
    Intervals::maxgaps(
      1,
      Intervals::unordered([
        Intervals::term("w1"),
        Intervals::term("w3"),
        Intervals::term("w4")
      ])
    )?
  );
  assert_ne!(
    source,
    Intervals::maxgaps(
      2,
      Intervals::unordered([
        Intervals::term("w1"),
        Intervals::term("w3"),
        Intervals::term("w4")
      ])
    )?
  );
  test.teardown_index()
}

#[test]
fn test_max_gaps_with_repeats() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::maxgaps(
    11,
    Intervals::ordered([
      Intervals::term("pease"),
      Intervals::term("pease"),
      Intervals::term("hot"),
    ])?,
  )?;
  test.check_intervals(&source, "field1", 1, &[&[], &[], &[0, 5], &[], &[], &[]])?;
  test.assert_gaps(&source, 2, "field1", &[3])?;
  test.teardown_index()
}

#[test]
fn test_max_gaps_with_only_repeats() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::maxgaps(
    1,
    Intervals::ordered([
      Intervals::or([Intervals::term("pease"), Intervals::term("hot")]),
      Intervals::or([Intervals::term("pease"), Intervals::term("hot")]),
    ])?,
  )?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[0, 2, 2, 3], &[3, 5, 5, 6], &[], &[0, 2, 2, 3], &[]],
  )?;
  test.assert_gaps(&source, 1, "field1", &[1, 0])?;
  test.teardown_index()
}

#[test]
fn test_nested_max_gaps() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::maxgaps(
    1,
    Intervals::unordered([
      Intervals::ordered([Intervals::term("w1"), Intervals::term("w3")])?,
      Intervals::term("w4").into(),
    ]),
  )?;
  test.check_intervals(
    &source,
    "field2",
    1,
    &[&[], &[], &[], &[], &[], &[0, 3, 3, 6, 4, 8]],
  )?;

  test.assert_gaps(&source, 5, "field2", &[0, 0, 1])?;

  let mut mi = test
    .get_matches(&source, 5, "field2")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 3, 0, 11)?;
  assert_match(&mut mi, 3, 6, 9, 20)?;
  assert_match(&mut mi, 4, 8, 12, 26)?;

  assert_eq!(3, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_minimum_should_match() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::at_least(
    3,
    [
      Intervals::term("porridge"),
      Intervals::term("hot"),
      Intervals::term("twelve"),
      Intervals::term("nine"),
      Intervals::term("pease"),
    ],
  );
  test.check_intervals(
    &source,
    "field1",
    3,
    &[
      &[],
      &[0, 2, 1, 3, 2, 4, 6, 11, 7, 17],
      &[3, 5, 4, 6, 5, 7, 6, 11, 7, 21],
      &[],
      &[0, 2, 1, 3, 2, 4, 6, 11, 7, 17, 11, 21],
      &[],
    ],
  )?;

  test.assert_gaps(&source, 1, "field1", &[0, 0, 0, 3, 8])?;

  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 2, 0, 18)?;
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 0, 0, 0, 5)?;
  assert_match(&mut subs, 1, 1, 6, 14)?;
  assert_match(&mut subs, 2, 2, 15, 18)?;
  assert!(!subs.next()?);
  assert!(mi.next()?);
  assert!(mi.next()?);
  assert_match(&mut mi, 6, 11, 41, 71)?;
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 6, 6, 41, 46)?;
  assert_match(&mut subs, 7, 7, 47, 55)?;
  assert_match(&mut subs, 11, 11, 67, 71)?;

  assert_eq!(3, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_min_should_match2() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::at_least(
    2,
    [
      Intervals::unordered([Intervals::term("alph"), Intervals::term("ran")]),
      Intervals::term("where").into(),
      Intervals::term("river").into(),
    ],
  );
  let mut mi = test
    .get_matches(&source, 1, "field2")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 4, 0, 27)?; // contains "where" and "river"
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 0, 0, 0, 5)?;
  assert_match(&mut subs, 4, 4, 22, 27)?;
  assert!(!subs.next()?);
  assert_match(&mut mi, 1, 5, 6, 31)?; // contains "river" and unordered("alph", "run")
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 1, 1, 6, 10)?;
  assert_match(&mut subs, 4, 4, 22, 27)?;
  assert_match(&mut subs, 5, 5, 28, 31)?;
  assert!(!subs.next()?);
  assert!(!mi.next()?);
  test.teardown_index()
}

#[test]
fn test_degenerate_min_should_match() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::ordered([
    Intervals::at_least(1, [Intervals::term("interest")]),
    Intervals::at_least(1, [Intervals::term("anyone")]),
  ])?;

  let mut mi = test
    .get_matches(&source, 0, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 2, 4, 11, 29)?;
  let mut subs = mi.get_sub_matches()?.expect("expected subs");
  assert_match(&mut subs, 2, 2, 11, 19)?;
  assert_match(&mut subs, 4, 4, 23, 29)?;
  assert!(!subs.next()?);
  assert!(!mi.next()?);
  test.teardown_index()
}

#[test]
fn test_no_match_min_should_match() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::at_least(4, [Intervals::term("a"), Intervals::term("b")]);
  test.check_intervals(&source, "field", 0, &[])?;
  test.teardown_index()
}

#[test]
fn test_defined_gaps() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::phrase([
    IntervalsSourceEnum::from(Intervals::term("pease")),
    Intervals::extend(Intervals::term("cold"), 1, 1).into(),
    Intervals::term("porridge").into(),
  ])?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[3, 7], &[0, 4], &[], &[3, 7], &[]],
  )?;
  assert_eq!(5, source.min_extent());

  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 3, 7, -1, -1)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 3, 3, 20, 25)?;
  assert_match(&mut sub, 4, 6, -1, -1)?;
  assert_match(&mut sub, 7, 7, 47, 55)?;

  let source = Intervals::extend(Intervals::term("w1"), 5, i32::MAX);
  test.check_intervals(
    &source,
    "field2",
    1,
    &[
      &[],
      &[],
      &[],
      &[],
      &[],
      &[0, i32::MAX - 1, 0, i32::MAX - 1, 5, i32::MAX - 1],
    ],
  )?;

  assert_eq!(i32::MAX, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_after() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::after(
    Intervals::term("porridge"),
    Intervals::ordered([Intervals::term("pease"), Intervals::term("cold")])?,
  )?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[7, 7], &[4, 4, 7, 7], &[], &[7, 7], &[]],
  )?;

  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 7, 7, 47, 55)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 7, 7, 47, 55)?;
  assert!(!sub.next()?);

  assert_eq!(1, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_before() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::before(Intervals::term("cold"), Intervals::term("twelve"))?;
  test.check_intervals(
    &source,
    "field1",
    2,
    &[&[], &[], &[2, 2], &[], &[5, 5], &[]],
  )?;
  assert_eq!(1, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_within() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::within(
    Intervals::term("hot"),
    6,
    Intervals::or([Intervals::term("porridge"), Intervals::term("fraggle")]),
  )?;
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[2, 2], &[5, 5, 21, 21], &[], &[2, 2], &[]],
  )?;
  assert_eq!(1, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_overlapping() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::overlapping(
    Intervals::unordered([Intervals::term("hot"), Intervals::term("porridge")]),
    Intervals::unordered([Intervals::term("cold"), Intervals::term("pease")]),
  );
  test.check_intervals(
    &source,
    "field1",
    3,
    &[&[], &[2, 4, 7, 17], &[5, 7, 7, 21], &[], &[2, 4], &[]],
  )?;

  test.assert_gaps(&source, 2, "field1", &[1, 13])?;

  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 2, 4, 15, 34)?;
  let mut sub = mi.get_sub_matches()?.expect("expected sub");
  assert_match(&mut sub, 2, 2, 15, 18)?;
  assert_match(&mut sub, 4, 4, 26, 34)?;
  assert!(!sub.next()?);
  assert_match(&mut mi, 7, 17, 47, 99)?;

  assert_eq!(2, source.min_extent());
  test.teardown_index()
}

#[test]
fn test_fixed_field() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::phrase([
    IntervalsSourceEnum::from(Intervals::term("alph")),
    Intervals::fix_field("field1", Intervals::term("hot")).into(),
  ])?;

  // We search in field2, but 'hot' will report intervals from field1
  test.check_intervals(&source, "field2", 1, &[&[], &[1, 2], &[], &[], &[], &[]])?;

  let mut mi = test
    .get_matches(&source, 1, "field2")?
    .expect("expected mi");
  assert_match(&mut mi, 1, 2, 6, 18)?;
  test.teardown_index()
}

#[test]
fn test_prefix() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::prefix("p")?;
  test.check_intervals(
    &source,
    "field1",
    5,
    &[
      &[],
      &[0, 0, 1, 1, 3, 3, 4, 4, 6, 6, 7, 7, 10, 10, 27, 27],
      &[0, 0, 1, 1, 3, 3, 4, 4, 6, 6, 7, 7, 10, 10],
      &[7, 7],
      &[0, 0, 1, 1, 3, 3, 4, 4, 6, 6, 7, 7, 10, 10],
      &[0, 0],
    ],
  )?;
  let mut mi = test
    .get_matches(&source, 1, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 0, 0, 0, 5)?;
  assert_match(&mut mi, 1, 1, 6, 14)?;

  let no_such = Intervals::prefix("qqq")?;
  test.check_intervals(&no_such, "field1", 0, &[])?;

  let s = Intervals::prefix_with_max_expansions("p", 1)?;

  let error = test
    .searcher
    .get_leaf_contexts()?
    .iter()
    .try_for_each(|ctx| s.intervals("field1", ctx).map(|_| ()))
    .expect_err("expansion limit");
  let LuceneErrorKind::IllegalState(e) = error.kind() else {
    panic!("{error}")
  };
  assert_eq!(
    "Automaton [p*] expanded to too many terms (limit 1)",
    e.message
  );

  check_visits(&Intervals::prefix("p")?, 1, &[])?;
  test.teardown_index()
}

#[test]
fn test_wildcard() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::wildcard("?ot")?;
  test.check_intervals(
    &source,
    "field1",
    4,
    &[
      &[],
      &[2, 2, 10, 10, 17, 17, 27, 27],
      &[5, 5, 10, 10, 21, 21],
      &[3, 3],
      &[2, 2, 10, 10, 17, 17],
      &[],
    ],
  )?;
  let mut mi = test
    .get_matches(&source, 4, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 2, 2, 15, 18)?;
  assert_match(&mut mi, 10, 10, 63, 66)?;
  assert_match(&mut mi, 17, 17, 97, 100)?;
  let s = Intervals::wildcard_with_max_expansions("?ot", 1)?;
  let error = test
    .searcher
    .get_leaf_contexts()?
    .iter()
    .try_for_each(|ctx| s.intervals("field1", ctx).map(|_| ()))
    .expect_err("expansion limit");
  let LuceneErrorKind::IllegalState(e) = error.kind() else {
    panic!("{error}")
  };
  assert_eq!(
    "Automaton [?ot] expanded to too many terms (limit 1)",
    e.message
  );

  check_visits(&Intervals::wildcard("p??")?, 1, &[])?;
  test.teardown_index()
}

#[test]
fn test_regexp() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::regexp(".ot")?;
  test.check_intervals(
    &source,
    "field1",
    4,
    &[
      &[],
      &[2, 2, 10, 10, 17, 17, 27, 27],
      &[5, 5, 10, 10, 21, 21],
      &[3, 3],
      &[2, 2, 10, 10, 17, 17],
      &[],
    ],
  )?;
  let mut mi = test
    .get_matches(&source, 4, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 2, 2, 15, 18)?;
  assert_match(&mut mi, 10, 10, 63, 66)?;
  assert_match(&mut mi, 17, 17, 97, 100)?;
  let s = Intervals::regexp_with_max_expansions(".ot", 1)?;
  let error = test
    .searcher
    .get_leaf_contexts()?
    .iter()
    .try_for_each(|ctx| s.intervals("field1", ctx).map(|_| ()))
    .expect_err("expansion limit");
  let LuceneErrorKind::IllegalState(e) = error.kind() else {
    panic!("{error}")
  };
  assert_eq!(
    "Automaton [.ot] expanded to too many terms (limit 1)",
    e.message
  );

  check_visits(&Intervals::regexp("p.*")?, 1, &[])?;
  test.teardown_index()
}

#[test]
fn test_fuzzy_term() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::fuzzy_term("kot", 1)?; // matches 'pot'
  test.check_intervals(
    &source,
    "field1",
    4,
    &[
      &[],
      &[2, 2, 10, 10, 17, 17, 27, 27],
      &[5, 5, 10, 10, 21, 21],
      &[3, 3],
      &[2, 2, 10, 10, 17, 17],
      &[],
    ],
  )?;
  let mut mi = test
    .get_matches(&source, 4, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 2, 2, 15, 18)?;
  assert_match(&mut mi, 10, 10, 63, 66)?;
  assert_match(&mut mi, 17, 17, 97, 100)?;

  // Check limits.
  let s = Intervals::fuzzy_term_with_options(
    "kot",
    1,
    FuzzyQuery::DEFAULT_PREFIX_LENGTH,
    FuzzyQuery::DEFAULT_TRANSPOSITIONS,
    1,
  )?;
  let error = test
    .searcher
    .get_leaf_contexts()?
    .iter()
    .try_for_each(|ctx| s.intervals("field1", ctx).map(|_| ()))
    .expect_err("expansion limit");
  let LuceneErrorKind::IllegalState(e) = error.kind() else {
    panic!("{error}")
  };
  assert_eq!(
    "Automaton [kot~1] expanded to too many terms (limit 1)",
    e.message
  );

  check_visits(
    &Intervals::fuzzy_term("kot", FuzzyQuery::DEFAULT_MAX_EDITS)?,
    1,
    &[],
  )?;
  test.teardown_index()
}

#[test]
fn test_range() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::range(Some("cold"), Some("hot"), true, true)?;
  test.check_intervals(
    &source,
    "field1",
    6,
    &[
      &[5, 5],
      &[2, 2, 5, 5, 12, 12, 17, 17, 21, 21, 29, 29],
      &[2, 2, 5, 5, 12, 12, 17, 17, 21, 21, 27, 27],
      &[1, 1, 3, 3, 4, 4],
      &[2, 2, 5, 5, 17, 17],
      &[2, 2],
    ],
  )?;
  let mut mi = test
    .get_matches(&source, 3, "field1")?
    .expect("expected mi");
  assert_match(&mut mi, 1, 1, 4, 8)?;
  assert_match(&mut mi, 3, 3, 15, 18)?;
  assert_match(&mut mi, 4, 4, 19, 24)?;
  let s = Intervals::range_with_max_expansions(Some("cold"), Some("hot"), true, true, 1)?;
  let error = test
    .searcher
    .get_leaf_contexts()?
    .iter()
    .try_for_each(|ctx| s.intervals("field1", ctx).map(|_| ()))
    .expect_err("expansion limit");
  let LuceneErrorKind::IllegalState(e) = error.kind() else {
    panic!("{error}")
  };
  assert_eq!(
    "Automaton [{cold,hot}] expanded to too many terms (limit 1)",
    e.message
  );

  check_visits(&source, 1, &[])?;
  test.teardown_index()
}

#[test]
fn test_open_ended_range() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  {
    let source = Intervals::range(Some("porridge"), None, false, false)?;
    test.check_intervals(
      &source,
      "field1",
      5,
      &[
        &[3, 3],
        &[9, 9, 10, 10, 14, 14, 18, 18, 22, 22, 26, 26, 27, 27],
        &[9, 9, 10, 10, 11, 11, 14, 14, 18, 18, 22, 22, 26, 26],
        &[8, 8],
        &[9, 9, 10, 10, 12, 12, 14, 14, 18, 18, 21, 21],
        &[],
      ],
    )?;
    let mut mi = test
      .get_matches(&source, 3, "field1")?
      .expect("expected mi");
    assert_match(&mut mi, 8, 8, 37, 41)?;
  }

  {
    let source = Intervals::range(None, Some("anyone"), false, true)?;
    test.check_intervals(&source, "field1", 1, &[&[4, 4], &[], &[], &[], &[], &[]])?;
    let mut mi = test
      .get_matches(&source, 0, "field1")?
      .expect("expected mi");
    assert_match(&mut mi, 4, 4, 23, 29)?;
  }
  test.teardown_index()
}

#[test]
fn test_wrapped_filters() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let source = Intervals::or([
    Intervals::term("nine").into(),
    Intervals::maxgaps(
      1,
      Intervals::or([
        Intervals::ordered([Intervals::term("pease"), Intervals::term("hot")])?,
        Intervals::ordered([Intervals::term("pease"), Intervals::term("cold")])?,
      ]),
    )?,
  ]);
  test.check_intervals(
    &source,
    "field1",
    3,
    &[
      &[],
      &[0, 2, 3, 5, 11, 11, 28, 28],
      &[0, 2, 3, 5],
      &[],
      &[0, 2, 3, 5, 11, 11],
      &[],
    ],
  )?;
  test.teardown_index()
}

#[test]
fn test_multi_term() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  let re = RegExp::from_string("p.*e")?;
  let automaton = Operations::determinize(
    &re.to_automaton()?,
    Operations::DEFAULT_DETERMINIZE_WORK_LIMIT,
  )?
  .into_owned();
  let source = Intervals::multiterm(
    CompiledAutomaton::from_automaton(automaton.clone())?,
    re.to_string(),
  )?;

  test.check_intervals(
    &source,
    "field1",
    5,
    &[
      &[],
      &[0, 0, 1, 1, 3, 3, 4, 4, 6, 6, 7, 7],
      &[0, 0, 1, 1, 3, 3, 4, 4, 6, 6, 7, 7],
      &[7, 7],
      &[0, 0, 1, 1, 3, 3, 4, 4, 6, 6, 7, 7],
      &[0, 0],
    ],
  )?;
  let s = Intervals::multiterm_with_max_expansions(
    CompiledAutomaton::from_automaton(automaton)?,
    1,
    re.to_string(),
  )?;
  let error = test
    .searcher
    .get_leaf_contexts()?
    .iter()
    .try_for_each(|ctx| s.intervals("field1", ctx).map(|_| ()))
    .expect_err("expansion limit");
  let LuceneErrorKind::IllegalState(e) = error.kind() else {
    panic!("{error}")
  };
  assert_eq!(
    "Automaton [\\p(.)*\\e] expanded to too many terms (limit 1)",
    e.message
  );

  check_visits(&source, 1, &[])?;
  test.teardown_index()
}

// Basic equality and inequality checks for instances created by the factories.
#[test]
fn test_equality() -> Result<()> {
  let test = TestIntervals::setup_index()?;
  assert_eq!(Intervals::term("wibble"), Intervals::term("wibble"));
  assert_eq!(
    Intervals::prefix_with_max_expansions("p", 1)?,
    Intervals::prefix_with_max_expansions("p", 1)?
  );
  assert_eq!(
    Intervals::fuzzy_term("kot", 1)?,
    Intervals::fuzzy_term("kot", 1)?
  );
  assert_eq!(Intervals::regexp(".*ot")?, Intervals::regexp(".*ot")?);
  assert_eq!(Intervals::wildcard("*.txt")?, Intervals::wildcard("*.txt")?);
  assert_eq!(
    Intervals::range(Some("cold"), Some("hot"), true, true)?,
    Intervals::range(Some("cold"), Some("hot"), true, true)?
  );

  assert_ne!(Intervals::term("wibble"), Intervals::term("wobble"));
  assert_ne!(
    Intervals::prefix_with_max_expansions("p", 1)?,
    Intervals::prefix_with_max_expansions("b", 1)?
  );
  assert_ne!(
    Intervals::fuzzy_term("kot", 1)?,
    Intervals::fuzzy_term("kof", 1)?
  );
  assert_ne!(Intervals::regexp(".*ot")?, Intervals::regexp(".*at")?);
  assert_ne!(Intervals::wildcard("*.txt")?, Intervals::wildcard("*.tat")?);
  assert_ne!(
    Intervals::range(Some("warm"), Some("hot"), true, true)?,
    Intervals::range(Some("cold"), Some("hot"), true, true)?
  );
  test.teardown_index()
}
