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
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode::TopScores;
use crate::core::search::scorer_supplier::ScorerSupplier;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::Weight;
use crate::core::util::bit_set::BitSet;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::join::{
  BitSetProducer, CheckJoinIndex, QueryBitSetProducer, ScoreMode, ToParentBlockJoinQuery,
};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_log_merge_policy_with_cfs, new_searcher,
  new_string_field, random,
};
use rand::RngExt;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestBlockJoinScorer;

#[test]
fn test_score_none() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  // retain doc id order
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
  let mut field_types = HashMap::new();
  let mut docs = Vec::new();
  for i in 0..10 {
    docs.clear();
    for j in 0..i {
      let mut child = Document::new();
      child.add(new_string_field(
        &mut random,
        "value",
        j.to_string(),
        Store::Yes,
        &mut field_types,
      )?);
      docs.push(child);
    }
    let mut parent = Document::new();
    parent.add(new_string_field(
      &mut random,
      "docType",
      "parent",
      Store::No,
      &mut field_types,
    )?);
    parent.add(new_string_field(
      &mut random,
      "value",
      i.to_string(),
      Store::Yes,
      &mut field_types,
    )?);
    docs.push(parent);
    w.add_documents(&mut random, &mut docs)?;
  }
  w.force_merge(&mut random, 1)?;

  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader.clone())?;

  // Create a filter that defines "parent" documents in the index - in this case resumes
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "parent")));
  CheckJoinIndex::check(reader.clone(), &parents_filter)?;

  let child_query = MatchAllDocsQuery::new();
  let query = ToParentBlockJoinQuery::new(child_query, parents_filter.clone(), ScoreMode::None);

  let weight = searcher.create_weight(searcher.rewrite(query)?, TopScores, 1.0)?;
  let context = &searcher.get_leaf_contexts()?[0];

  let mut scorer = weight.scorer(context, &searcher)?.unwrap();
  let bits = parents_filter
    .get_bit_set(&searcher.get_leaf_contexts()?[0], &searcher)?
    .unwrap();
  let mut parent = 0;
  for _ in 0..9 {
    parent = bits.next_set_bit(parent + 1);
    assert_eq!(parent as i32, scorer.next_doc()?);
  }
  assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);

  let mut ss = weight.scorer_supplier(context, &searcher)?.unwrap();
  ss.set_top_level_scoring_clause()?;
  scorer = ss.get(i64::MAX, context, &searcher)?;
  scorer.set_min_competitive_score(0.0)?;
  parent = 0;
  for _ in 0..9 {
    parent = bits.next_set_bit(parent + 1);
    assert_eq!(parent as i32, scorer.next_doc()?);
  }
  assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);

  ss = weight.scorer_supplier(context, &searcher)?.unwrap();
  ss.set_top_level_scoring_clause()?;
  scorer = ss.get(i64::MAX, context, &searcher)?;
  scorer.set_min_competitive_score(0.0f32.next_up())?;
  assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);

  ss = weight.scorer_supplier(context, &searcher)?.unwrap();
  ss.set_top_level_scoring_clause()?;
  scorer = ss.get(i64::MAX, context, &searcher)?;
  assert_eq!(2, scorer.next_doc()?);
  scorer.set_min_competitive_score(0.0f32.next_up())?;
  assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);

  reader.close()?;
  dir.close()
}

#[test]
fn test_score_max() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let mut config = new_index_writer_config(&mut random)?;
    // retain doc id order
    let use_cfs = random.random();
    config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
    let w = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let mut field_types = HashMap::new();
      let blocks: &[&[&[&str]]] = &[
        &[&["A", "B"], &["A", "B", "C"]],
        &[&["A"], &["B"]],
        &[&[]],
        &[&["A", "B", "C"], &["A", "B", "C", "D"]],
        &[&["B"]],
        &[&["B", "C"], &["A", "B"], &["A", "C"]],
      ];
      for &values in blocks {
        let mut docs = Vec::new();
        for &value in values {
          let mut child_doc = Document::new();
          child_doc.add(new_string_field(
            &mut random,
            "type",
            "child",
            Store::No,
            &mut field_types,
          )?);
          for &v in value {
            child_doc.add(new_string_field(
              &mut random,
              "value",
              v,
              Store::No,
              &mut field_types,
            )?);
          }
          docs.push(child_doc);
        }

        let mut parent_doc = Document::new();
        parent_doc.add(new_string_field(
          &mut random,
          "type",
          "parent",
          Store::No,
          &mut field_types,
        )?);
        docs.push(parent_doc);

        w.add_documents(&mut random, docs)?;
      }

      w.force_merge(&mut random, 1)
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| w.close(&mut random))),
    )?;

    let reader = Arc::new(directory_reader::open(dir.clone())?);
    let result = catch_unwind(AssertUnwindSafe(|| {
      let searcher = new_searcher(&mut random, reader.clone())?;

      let mut builder = Builder::new();
      builder.add(
        BoostQuery::new(
          ConstantScoreQuery::new(TermQuery::new(Term::from_text("value", "A"))),
          2.0,
        )?,
        Occur::Should,
      )?;
      builder.add(
        ConstantScoreQuery::new(TermQuery::new(Term::from_text("value", "B"))),
        Occur::Should,
      )?;
      builder.add(
        BoostQuery::new(
          ConstantScoreQuery::new(TermQuery::new(Term::from_text("value", "C"))),
          3.0,
        )?,
        Occur::Should,
      )?;
      builder.add(
        BoostQuery::new(
          ConstantScoreQuery::new(TermQuery::new(Term::from_text("value", "D"))),
          4.0,
        )?,
        Occur::Should,
      )?;
      let child_query = builder.build();
      let parents_filter =
        QueryBitSetProducer::new(TermQuery::new(Term::from_text("type", "parent")));
      let parent_query = ToParentBlockJoinQuery::new(child_query, parents_filter, ScoreMode::Max);

      let weight = searcher.create_weight(searcher.rewrite(parent_query)?, TopScores, 1.0)?;
      let context = &searcher.get_leaf_contexts()?[0];
      let mut ss = weight.scorer_supplier(context, &searcher)?.unwrap();
      ss.set_top_level_scoring_clause()?;
      let mut scorer = ss.get(i64::MAX, context, &searcher)?;

      assert_eq!(2, scorer.next_doc()?);
      assert_eq!(2.0 + 1.0 + 3.0, scorer.score()?);

      assert_eq!(5, scorer.next_doc()?);
      assert_eq!(2.0, scorer.score()?);

      assert_eq!(10, scorer.next_doc()?);
      assert_eq!(2.0 + 1.0 + 3.0 + 4.0, scorer.score()?);

      assert_eq!(12, scorer.next_doc()?);
      assert_eq!(1.0, scorer.score()?);

      assert_eq!(16, scorer.next_doc()?);
      assert_eq!(2.0 + 3.0, scorer.score()?);

      assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);

      let context = &searcher.get_leaf_contexts()?[0];
      ss = weight.scorer_supplier(context, &searcher)?.unwrap();
      ss.set_top_level_scoring_clause()?;
      scorer = ss.get(i64::MAX, context, &searcher)?;
      scorer.set_min_competitive_score(6.0)?;

      assert_eq!(2, scorer.next_doc()?);
      assert_eq!(2.0 + 1.0 + 3.0, scorer.score()?);

      assert_eq!(10, scorer.next_doc()?);
      assert_eq!(2.0 + 1.0 + 3.0 + 4.0, scorer.score()?);

      assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);

      let context = &searcher.get_leaf_contexts()?[0];
      ss = weight.scorer_supplier(context, &searcher)?.unwrap();
      ss.set_top_level_scoring_clause()?;
      scorer = ss.get(i64::MAX, context, &searcher)?;

      assert_eq!(2, scorer.next_doc()?);
      assert_eq!(2.0 + 1.0 + 3.0, scorer.score()?);

      scorer.set_min_competitive_score(11.0)?;

      assert_eq!(NO_MORE_DOCS, scorer.next_doc()?);
      Ok(())
    }));
    IOUtils::use_or_suppress_caught_result(
      result,
      catch_unwind(AssertUnwindSafe(|| reader.close())),
    )
  }));
  IOUtils::use_or_suppress_caught_result(result, catch_unwind(AssertUnwindSafe(|| dir.close())))
}
