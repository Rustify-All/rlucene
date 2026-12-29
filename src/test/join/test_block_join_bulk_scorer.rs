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
use crate::core::document::field_type::FieldType;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::bulk_scorer::BulkScorer;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::doc_id_set_iterator::{EmptyDISI, NO_MORE_DOCS};
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode as SearchScoreMode;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::Weight;
use crate::core::store::directory::DirEnum;
use crate::core::util::bits::MatchAllBits;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::join::{QueryBitSetProducer, ScoreMode, ToParentBlockJoinQuery};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_log_merge_policy_with_cfs, new_searcher,
  new_string_field, random, random_multiplier,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::prelude::IndexedRandom;
use rand::{Rng, RngExt};
use std::collections::{HashMap, HashSet};
use std::fmt::{self, Display, Formatter};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestBlockJoinBulkScorer;

const TYPE_FIELD_NAME: &str = "type";
const VALUE_FIELD_NAME: &str = "value";
const PARENT_FILTER_VALUE: &str = "parent";
const CHILD_FILTER_VALUE: &str = "child";

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[allow(non_camel_case_types)]
enum MatchValue {
  MATCH_A = 1,
  MATCH_B = 2,
  MATCH_C = 3,
  MATCH_D = 4,
}

impl MatchValue {
  const VALUES: [Self; 4] = [Self::MATCH_A, Self::MATCH_B, Self::MATCH_C, Self::MATCH_D];

  const fn get_text(self) -> &'static str {
    match self {
      Self::MATCH_A => "A",
      Self::MATCH_B => "B",
      Self::MATCH_C => "C",
      Self::MATCH_D => "D",
    }
  }

  fn get_score(self) -> i32 {
    self as i32
  }
}

impl Display for MatchValue {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(self.get_text())
  }
}

impl MatchValue {
  fn random(random: &mut impl Rng) -> Self {
    *Self::VALUES.choose(random).unwrap()
  }
}

struct ChildDocMatch {
  #[allow(dead_code)]
  doc_id: i32,
  matches: Vec<MatchValue>,
}

impl ChildDocMatch {
  fn new(doc_id: i32, matches: Vec<MatchValue>) -> Self {
    Self { doc_id, matches }
  }
}

fn populate_random_index(
  writer: &RandomIndexWriter<DirEnum>,
  max_parent_doc_count: i32,
  max_child_doc_count: usize,
  max_child_doc_matches: usize,
  random: &mut impl Rng,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<HashMap<i32, Vec<ChildDocMatch>>> {
  let mut expected_matches = HashMap::new();

  let parent_doc_count = random.random_range(1..=max_parent_doc_count);
  let mut current_doc_id = 0;
  for _ in 0..parent_doc_count {
    let child_doc_count = random.random_range(0..=max_child_doc_count);
    let mut docs = Vec::with_capacity(child_doc_count);
    let mut child_doc_matches = Vec::with_capacity(child_doc_count);

    for _ in 0..child_doc_count {
      // Build a child doc
      let mut child_doc = Document::new();
      child_doc.add(new_string_field(
        random,
        TYPE_FIELD_NAME,
        CHILD_FILTER_VALUE,
        Store::No,
        field_types,
      )?);

      let match_count = random.random_range(0..=max_child_doc_matches);
      let mut match_values = Vec::with_capacity(match_count);
      for _ in 0..match_count {
        // Add a match to the child doc
        let match_value = MatchValue::random(random);
        match_values.push(match_value);
        child_doc.add(new_string_field(
          random,
          VALUE_FIELD_NAME,
          match_value.get_text(),
          Store::No,
          field_types,
        )?);
      }

      docs.push(child_doc);
      child_doc_matches.push(ChildDocMatch::new(current_doc_id, match_values));
      current_doc_id += 1;
    }

    // Build a parent doc
    let mut parent_doc = Document::new();
    parent_doc.add(new_string_field(
      random,
      TYPE_FIELD_NAME,
      PARENT_FILTER_VALUE,
      Store::No,
      field_types,
    )?);
    docs.push(parent_doc);

    // Don't add parent docs with no children to expectedMatches
    if child_doc_count > 0 {
      expected_matches.insert(current_doc_id, child_doc_matches);
    }
    current_doc_id += 1;

    writer.add_documents(random, docs)?;
  }

  Ok(expected_matches)
}

fn populate_static_index(writer: &RandomIndexWriter<DirEnum>, random: &mut impl Rng) -> Result<()> {
  // Use these vars to improve readability when defining the docs
  const A: &str = MatchValue::MATCH_A.get_text();
  const B: &str = MatchValue::MATCH_B.get_text();
  const C: &str = MatchValue::MATCH_C.get_text();
  const D: &str = MatchValue::MATCH_D.get_text();

  let mut field_types = HashMap::new();
  let blocks: &[&[&[&str]]] = &[
    &[&[A, B], &[A, B, C]],
    &[&[A], &[B]],
    &[&[]],
    &[&[A, B, C], &[A, B, C, D]],
    &[&[B]],
    &[&[B, C], &[A, B], &[A, C]],
  ];
  for &values in blocks {
    let mut docs = Vec::new();
    for &value in values {
      let mut child_doc = Document::new();
      child_doc.add(new_string_field(
        random,
        TYPE_FIELD_NAME,
        CHILD_FILTER_VALUE,
        Store::No,
        &mut field_types,
      )?);
      for &v in value {
        child_doc.add(new_string_field(
          random,
          VALUE_FIELD_NAME,
          v,
          Store::No,
          &mut field_types,
        )?);
      }
      docs.push(child_doc);
    }

    let mut parent_doc = Document::new();
    parent_doc.add(new_string_field(
      random,
      TYPE_FIELD_NAME,
      PARENT_FILTER_VALUE,
      Store::No,
      &mut field_types,
    )?);
    docs.push(parent_doc);

    writer.add_documents(random, docs)?;
  }
  Ok(())
}

fn compute_expected_scores(
  expected_matches: &HashMap<i32, Vec<ChildDocMatch>>,
  join_score_mode: ScoreMode,
  search_score_mode: SearchScoreMode,
) -> HashMap<i32, f32> {
  let mut expected_scores = HashMap::new();
  for (&parent_doc, matches) in expected_matches {
    // Filter out child docs with no matches since those will never contribute to the score
    let child_doc_matches: Vec<_> = matches.iter().filter(|m| !m.matches.is_empty()).collect();
    if child_doc_matches.is_empty() {
      continue;
    }

    let mut expected_score = 0.0f64;
    if search_score_mode.needs_scores() {
      let mut first_score = true;
      for child_doc_match in &child_doc_matches {
        let expected_child_doc_score = f64::from(compute_expected_score(child_doc_match));
        match join_score_mode {
          ScoreMode::Total | ScoreMode::Avg => expected_score += expected_child_doc_score,
          ScoreMode::Min => {
            expected_score = if first_score {
              expected_child_doc_score
            } else {
              expected_score.min(expected_child_doc_score)
            };
          },
          ScoreMode::Max => expected_score = expected_score.max(expected_child_doc_score),
          ScoreMode::None => {},
        }

        first_score = false;
      }

      if join_score_mode == ScoreMode::Avg {
        expected_score /= child_doc_matches.len() as f64;
      }
    }

    expected_scores.insert(parent_doc, expected_score as f32);
  }

  expected_scores
}

fn compute_expected_score(child_doc_match: &ChildDocMatch) -> f32 {
  let mut expected_score = 0.0f32;
  let match_value_set: HashSet<_> = child_doc_match.matches.iter().copied().collect();
  for match_value in match_value_set {
    expected_score += match_value.get_score() as f32;
  }

  expected_score
}

fn build_query(score_mode: ScoreMode) -> Result<ToParentBlockJoinQuery> {
  let mut child_query_builder = Builder::new();
  for match_value in MatchValue::VALUES {
    child_query_builder.add(
      BoostQuery::new(
        ConstantScoreQuery::new(TermQuery::new(Term::from_text(
          VALUE_FIELD_NAME,
          match_value.get_text(),
        ))),
        match_value.get_score() as f32,
      )?,
      Occur::Should,
    )?;
  }
  let parents_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text(
    TYPE_FIELD_NAME,
    PARENT_FILTER_VALUE,
  )));
  Ok(ToParentBlockJoinQuery::new(
    child_query_builder.build(),
    parents_filter,
    score_mode,
  ))
}

fn assert_scores(
  bulk_scorer: impl BulkScorer,
  score_mode: SearchScoreMode,
  min_score: Option<f32>,
  expected_scores: HashMap<i32, f32>,
) -> Result<()> {
  assert_scores_list(bulk_scorer, score_mode, min_score, &[expected_scores])
}

fn assert_scores_list(
  mut bulk_scorer: impl BulkScorer,
  score_mode: SearchScoreMode,
  min_score: Option<f32>,
  expected_scores_list: &[HashMap<i32, f32>],
) -> Result<()> {
  struct ScoreCollector<'a> {
    actual_scores: &'a mut HashMap<i32, f32>,
    score_mode: SearchScoreMode,
    min_score: Option<f32>,
    scorer_set: bool,
  }

  impl Display for ScoreCollector<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
      f.write_str("ScoreCollector")
    }
  }

  impl LeafCollector for ScoreCollector<'_> {
    type CompetitiveIterator<'a>
      = EmptyDISI
    where
      Self: 'a;

    fn set_scorer<SC: Scorable + ?Sized>(&mut self, scorer: &mut SC) -> Result<()> {
      // The borrowed scorer cannot be null. Keep track of setScorer before collect.
      self.scorer_set = true;
      if let Some(min_score) = self.min_score {
        scorer.set_min_competitive_score(min_score)?;
      }
      Ok(())
    }

    fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
      assert!(self.scorer_set);
      self.actual_scores.insert(
        doc,
        if self.score_mode.needs_scores() {
          scorer.score()?
        } else {
          0.0
        },
      );
      Ok(())
    }
  }

  let mut actual_scores = HashMap::new();
  bulk_scorer.score(
    &mut ScoreCollector {
      actual_scores: &mut actual_scores,
      score_mode,
      min_score,
      scorer_set: false,
    },
    None::<&MatchAllBits>,
    0,
    NO_MORE_DOCS,
  )?;

  if expected_scores_list.len() == 1 {
    assert_eq!(expected_scores_list[0], actual_scores);
  } else {
    assert_equals_to_one_of(expected_scores_list, &actual_scores);
  }
  Ok(())
}

fn assert_equals_to_one_of<T: PartialEq + fmt::Debug>(expected_list: &[T], actual: &T) {
  let mut found_match = false;
  for expected in expected_list {
    if expected == actual {
      found_match = true;
      break;
    }
  }

  if !found_match {
    panic!("expected one of: {expected_list:?} but was: {actual:?}");
  }
}

#[test]
fn test_score_random_indices() -> Result<()> {
  let mut random = random();
  let mut field_types = HashMap::new();
  let multiplier = random_multiplier();
  for _ in 0..200 * multiplier {
    let dir = new_directory_shared(&mut random)?;
    let result = catch_unwind(AssertUnwindSafe(|| {
      let mut config = new_index_writer_config(&mut random)?;
      // retain doc id order
      let use_cfs = random.random();
      config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
      let w = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
      let result = catch_unwind(AssertUnwindSafe(|| {
        let expected_matches = populate_random_index(
          &w,
          TestUtil::next_int(&mut random, 10 * multiplier, 30 * multiplier),
          20,
          3,
          &mut random,
          &mut field_types,
        )?;
        w.force_merge(&mut random, 1)?;
        Ok(expected_matches)
      }));
      let expected_matches = IOUtils::use_or_suppress_caught_result(
        result,
        catch_unwind(AssertUnwindSafe(|| w.close(&mut random))),
      )?;

      let reader = Arc::new(directory_reader::open(dir.clone())?);
      let result = catch_unwind(AssertUnwindSafe(|| {
        let searcher = new_searcher(&mut random, reader.clone())?;
        let join_score_mode = *ScoreMode::values().choose(&mut random).unwrap();
        let search_score_mode = *SearchScoreMode::values().choose(&mut random).unwrap();
        let expected_scores =
          compute_expected_scores(&expected_matches, join_score_mode, search_score_mode);

        let query = build_query(join_score_mode)?;
        let weight = searcher.create_weight(searcher.rewrite(query)?, search_score_mode, 1.0)?;
        let context = &searcher.get_leaf_contexts()?[0];
        let Some(mut ss) = weight.scorer_supplier(context, &searcher)? else {
          // Score supplier will be null when there are no matches
          assert!(expected_scores.is_empty());
          return Ok(());
        };

        assert_scores(
          ss.bulk_scorer(context, &searcher)?.unwrap(),
          search_score_mode,
          None,
          expected_scores,
        )
      }));
      IOUtils::use_or_suppress_caught_result(
        result,
        catch_unwind(AssertUnwindSafe(|| reader.close())),
      )
    }));
    IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| dir.close())))?;
  }
  Ok(())
}

#[test]
fn test_set_min_competitive_score_with_score_mode_max() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let mut config = new_index_writer_config(&mut random)?;
    // retain doc id order
    let use_cfs = random.random();
    config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
    let w = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
    let result = catch_unwind(AssertUnwindSafe(|| {
      populate_static_index(&w, &mut random)?;
      w.force_merge(&mut random, 1)
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| w.close(&mut random))),
    )?;

    let reader = Arc::new(directory_reader::open(dir.clone())?);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let searcher = new_searcher(&mut random, reader.clone())?;
      let query = build_query(ScoreMode::Max)?;
      let score_mode = SearchScoreMode::TopScores;
      let weight = searcher.create_weight(searcher.rewrite(query)?, score_mode, 1.0)?;

      {
        let expected_scores = HashMap::from([(2, 6.0), (5, 2.0), (10, 10.0), (12, 2.0), (16, 5.0)]);

        let context = &searcher.get_leaf_contexts()?[0];
        let mut ss = weight.scorer_supplier(context, &searcher)?.unwrap();
        ss.set_top_level_scoring_clause()?;
        assert_scores(
          ss.bulk_scorer(context, &searcher)?.unwrap(),
          score_mode,
          None,
          expected_scores,
        )?;
      }

      {
        // This test case has two potential results.
        // If all docs are scored in the same batch, then doc 16 is collected because
        // MaxScoreBulkScorer scores assuming A will match in doc 13, leading to a potential max
        // score of 6.
        // If the scoring is split across two or more batches, then doc 16 is not collected
        // because MaxScoreBulkScorer does not assume A will match in doc 13, leading to a
        // potential max score of 5.
        let expected_scores1 = HashMap::from([(2, 6.0), (10, 10.0)]);
        let expected_scores2 = HashMap::from([(2, 6.0), (10, 10.0), (16, 5.0)]);

        let context = &searcher.get_leaf_contexts()?[0];
        let mut ss = weight.scorer_supplier(context, &searcher)?.unwrap();
        ss.set_top_level_scoring_clause()?;
        assert_scores_list(
          ss.bulk_scorer(context, &searcher)?.unwrap(),
          score_mode,
          Some(6.0),
          &[expected_scores1, expected_scores2],
        )?;
      }

      {
        let expected_scores = HashMap::new();

        let context = &searcher.get_leaf_contexts()?[0];
        let mut ss = weight.scorer_supplier(context, &searcher)?.unwrap();
        ss.set_top_level_scoring_clause()?;
        assert_scores(
          ss.bulk_scorer(context, &searcher)?.unwrap(),
          score_mode,
          Some(11.0),
          expected_scores,
        )?;
      }
      Ok(())
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| reader.close())),
    )
  }));
  IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| dir.close())))
}

#[test]
fn test_set_min_competitive_score_with_score_mode_none() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let mut config = new_index_writer_config(&mut random)?;
    // retain doc id order
    let use_cfs = random.random();
    config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
    let w = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
    let result = catch_unwind(AssertUnwindSafe(|| {
      populate_static_index(&w, &mut random)?;
      w.force_merge(&mut random, 1)
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| w.close(&mut random))),
    )?;

    let reader = Arc::new(directory_reader::open(dir.clone())?);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let searcher = new_searcher(&mut random, reader.clone())?;
      let query = build_query(ScoreMode::None)?;
      let score_mode = SearchScoreMode::TopScores;
      let weight = searcher.create_weight(searcher.rewrite(query)?, score_mode, 1.0)?;

      {
        let expected_scores = HashMap::from([(2, 0.0), (5, 0.0), (10, 0.0), (12, 0.0), (16, 0.0)]);

        let context = &searcher.get_leaf_contexts()?[0];
        let mut ss = weight.scorer_supplier(context, &searcher)?.unwrap();
        ss.set_top_level_scoring_clause()?;
        assert_scores(
          ss.bulk_scorer(context, &searcher)?.unwrap(),
          score_mode,
          None,
          expected_scores,
        )?;
      }

      {
        let expected_scores = HashMap::from([(2, 0.0), (5, 0.0), (10, 0.0), (12, 0.0), (16, 0.0)]);

        let context = &searcher.get_leaf_contexts()?[0];
        let mut ss = weight.scorer_supplier(context, &searcher)?.unwrap();
        ss.set_top_level_scoring_clause()?;
        assert_scores(
          ss.bulk_scorer(context, &searcher)?.unwrap(),
          score_mode,
          Some(0.0),
          expected_scores,
        )?;
      }

      {
        let expected_scores = HashMap::new();

        let context = &searcher.get_leaf_contexts()?[0];
        let mut ss = weight.scorer_supplier(context, &searcher)?.unwrap();
        ss.set_top_level_scoring_clause()?;
        assert_scores(
          ss.bulk_scorer(context, &searcher)?.unwrap(),
          score_mode,
          Some(0.0f32.next_up()),
          expected_scores,
        )?;
      }
      Ok(())
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| reader.close())),
    )
  }));
  IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| dir.close())))
}
