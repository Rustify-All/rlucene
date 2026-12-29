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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::term::Term;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::search::boolean_clause::{BooleanClause, Occur};
use crate::core::search::boolean_query::Builder;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::query::Query;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::Weight;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::store::directory::DirEnum;
use crate::core::util::bits::Bits;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::join::{
  BitSetProducer, QueryBitSetProducer, ScoreMode as JoinScoreMode, ToChildBlockJoinQuery,
  ToParentBlockJoinQuery,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_merge_policy_with_mock_mp, new_string_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::prelude::IndexedRandom;
use rand::{Rng, RngExt};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

const AMOUNT_OF_SEGMENTS: usize = 5;
const AMOUNT_OF_PARENT_DOCS: usize = 10;
const AMOUNT_OF_CHILD_DOCS: usize = 5;
const AMOUNT_OF_DOCS_IN_SEGMENT: usize =
  AMOUNT_OF_PARENT_DOCS + AMOUNT_OF_PARENT_DOCS * AMOUNT_OF_CHILD_DOCS;

struct TestBlockJoinValidation {
  directory: Arc<DirEnum>,
  index_searcher: DefaultIndexSearchCR,
  parents_filter: QueryBitSetProducer,
}

impl TestBlockJoinValidation {
  fn set_up(random: &mut impl Rng) -> Result<Self> {
    let directory = new_directory_shared(random)?;
    let mut config = IndexWriterConfig::with_analyzer(MockAnalyzer::new(random))?;
    config.set_merge_policy(new_merge_policy_with_mock_mp(random, false)?);
    let index_writer = IndexWriter::new(directory.clone(), config)?;
    let mut field_to_type = HashMap::new();
    for i in 0..AMOUNT_OF_SEGMENTS {
      let segment_docs = create_docs_for_segment(i, random, &mut field_to_type)?;
      index_writer.add_documents(segment_docs)?;
      index_writer.commit()?;
    }
    let index_reader = directory_reader::open_from_writer(&index_writer)?;
    index_writer.close()?;
    let index_searcher = IndexSearcher::new(index_reader.get_context()?)?;
    let parents_filter =
      QueryBitSetProducer::new(WildcardQuery::new(Term::from_text("parent", "*"))?);
    Ok(Self {
      directory,
      index_searcher,
      parents_filter,
    })
  }

  fn tear_down(self) -> Result<()> {
    self.index_searcher.get_index_reader().close()?;
    self.directory.close()
  }
}

#[test]
fn test_next_doc_validation_for_to_parent_bjq() -> Result<()> {
  let mut random = random();
  let test = TestBlockJoinValidation::set_up(&mut random)?;
  let test_result = catch_unwind(AssertUnwindSafe(|| {
    // TODO: This test is broken when score mode is None because BlockJoinScorer#scoreChildDocs does
    // not advance the child approximation. Adjust this test once that is fixed.
    let valid_score_modes = [
      JoinScoreMode::Avg,
      JoinScoreMode::Max,
      JoinScoreMode::Total,
      JoinScoreMode::Min,
    ];
    let parent_query_with_random_child =
      create_children_query_with_one_parent(get_random_child_number(0, &mut random), &mut random)?;
    let block_join_query = ToParentBlockJoinQuery::new(
      parent_query_with_random_child,
      test.parents_filter.clone(),
      *valid_score_modes.choose(&mut random).unwrap(),
    );
    let expected = test
      .index_searcher
      .search(block_join_query, 1)
      .map(|_| ())
      .unwrap_err();
    assert!(expected.is_illegal_state_error());
    assert!(
      expected
        .to_string()
        .contains("Child query must not match same docs with parent filter")
    );
    Ok(())
  }));
  let tear_down_result = catch_unwind(AssertUnwindSafe(|| test.tear_down()));
  IOUtils::use_or_suppress_caught_result(test_result, tear_down_result)
}

#[test]
fn test_next_doc_validation_for_to_child_bjq() -> Result<()> {
  let mut random = random();
  let test = TestBlockJoinValidation::set_up(&mut random)?;
  let test_result = catch_unwind(AssertUnwindSafe(|| {
    let parent_query_with_random_child =
      create_parents_query_with_one_child(get_random_child_number(0, &mut random), &mut random)?;

    let block_join_query =
      ToChildBlockJoinQuery::new(parent_query_with_random_child, test.parents_filter.clone());

    let expected = test
      .index_searcher
      .search(block_join_query, 1)
      .map(|_| ())
      .unwrap_err();
    assert!(expected.is_illegal_state_error());
    assert!(
      expected
        .to_string()
        .contains(ToChildBlockJoinQuery::INVALID_QUERY_MESSAGE)
    );
    Ok(())
  }));
  let tear_down_result = catch_unwind(AssertUnwindSafe(|| test.tear_down()));
  IOUtils::use_or_suppress_caught_result(test_result, tear_down_result)
}

#[test]
fn test_advance_validation_for_to_child_bjq() -> Result<()> {
  let mut random = random();
  let test = TestBlockJoinValidation::set_up(&mut random)?;
  let test_result = catch_unwind(AssertUnwindSafe(|| {
    let parent_query = MatchAllDocsQuery::new();
    let block_join_query = ToChildBlockJoinQuery::new(parent_query, test.parents_filter.clone());

    let context = &test.index_searcher.get_leaf_contexts()?[0];
    let weight = test.index_searcher.create_weight(
      test.index_searcher.rewrite(block_join_query)?,
      ScoreMode::Complete,
      1.0,
    )?;
    let mut scorer = weight.scorer(context, &test.index_searcher)?.unwrap();
    let parent_docs = test
      .parents_filter
      .get_bit_set(context, &test.index_searcher)?
      .unwrap();

    let target = loop {
      // make the parent scorer advance to a doc ID which is not a parent
      let target = TestUtil::next_int(&mut random, 0, context.reader().max_doc()? - 2);
      if !parent_docs.get((target + 1) as usize)? {
        break target;
      }
    };

    let illegal_target = target;
    let expected = scorer.advance(illegal_target).unwrap_err();
    assert!(expected.is_illegal_state_error());
    assert!(
      expected
        .to_string()
        .contains(ToChildBlockJoinQuery::INVALID_QUERY_MESSAGE)
    );
    Ok(())
  }));
  let tear_down_result = catch_unwind(AssertUnwindSafe(|| test.tear_down()));
  IOUtils::use_or_suppress_caught_result(test_result, tear_down_result)
}

fn create_docs_for_segment(
  segment_number: usize,
  random: &mut impl Rng,
  field_to_type: &mut HashMap<String, FieldType>,
) -> Result<Vec<Document>> {
  let mut blocks = Vec::with_capacity(AMOUNT_OF_PARENT_DOCS);
  for i in 0..AMOUNT_OF_PARENT_DOCS {
    blocks.push(create_parent_doc_with_children(
      segment_number,
      i,
      random,
      field_to_type,
    )?);
  }
  let mut result = Vec::with_capacity(AMOUNT_OF_DOCS_IN_SEGMENT);
  for block in blocks {
    result.extend(block);
  }
  Ok(result)
}

fn create_parent_doc_with_children(
  segment_number: usize,
  parent_number: usize,
  random: &mut impl Rng,
  field_to_type: &mut HashMap<String, FieldType>,
) -> Result<Vec<Document>> {
  let mut result = Vec::with_capacity(AMOUNT_OF_CHILD_DOCS + 1);
  for i in 0..AMOUNT_OF_CHILD_DOCS {
    result.push(create_child_doc(
      segment_number,
      parent_number,
      i,
      random,
      field_to_type,
    )?);
  }
  result.push(create_parent_doc(
    segment_number,
    parent_number,
    random,
    field_to_type,
  )?);
  Ok(result)
}

fn create_parent_doc(
  segment_number: usize,
  parent_number: usize,
  random: &mut impl Rng,
  field_to_type: &mut HashMap<String, FieldType>,
) -> Result<Document> {
  let mut result = Document::new();
  result.add(new_string_field(
    random,
    "id",
    create_field_value(&[segment_number * AMOUNT_OF_PARENT_DOCS + parent_number]),
    Store::Yes,
    field_to_type,
  )?);
  result.add(new_string_field(
    random,
    "parent",
    create_field_value(&[parent_number]),
    Store::No,
    field_to_type,
  )?);
  result.add(new_string_field(
    random,
    "common_field",
    "1",
    Store::No,
    field_to_type,
  )?);
  Ok(result)
}

fn create_child_doc(
  segment_number: usize,
  parent_number: usize,
  child_number: usize,
  random: &mut impl Rng,
  field_to_type: &mut HashMap<String, FieldType>,
) -> Result<Document> {
  let mut result = Document::new();
  result.add(new_string_field(
    random,
    "id",
    create_field_value(&[
      segment_number * AMOUNT_OF_PARENT_DOCS + parent_number,
      child_number,
    ]),
    Store::Yes,
    field_to_type,
  )?);
  result.add(new_string_field(
    random,
    "child",
    create_field_value(&[child_number]),
    Store::No,
    field_to_type,
  )?);
  result.add(new_string_field(
    random,
    "common_field",
    "1",
    Store::No,
    field_to_type,
  )?);
  Ok(result)
}

fn create_field_value(document_numbers: &[usize]) -> String {
  let mut string_builder = String::new();
  for document_number in document_numbers {
    if !string_builder.is_empty() {
      string_builder.push('_');
    }
    string_builder.push_str(&document_number.to_string());
  }
  string_builder
}

fn create_children_query_with_one_parent(
  child_number: usize,
  random: &mut impl Rng,
) -> Result<Query> {
  let child_query = TermQuery::new(Term::from_text(
    "child",
    create_field_value(&[child_number]),
  ));
  let random_parent_query = TermQuery::new(Term::from_text(
    "id",
    create_field_value(&[get_random_parent_id(random)]),
  ));
  let mut children_query_with_random_parent = Builder::new();
  children_query_with_random_parent.add_clause(BooleanClause::new(child_query, Occur::Should))?;
  children_query_with_random_parent
    .add_clause(BooleanClause::new(random_parent_query, Occur::Should))?;
  Ok(children_query_with_random_parent.build().into())
}

fn create_parents_query_with_one_child(
  random_child_number: usize,
  random: &mut impl Rng,
) -> Result<Query> {
  let mut child_query_with_random_parent = Builder::new();
  let parents_query = TermQuery::new(Term::from_text(
    "parent",
    create_field_value(&[get_random_parent_number(random)]),
  ));
  child_query_with_random_parent.add_clause(BooleanClause::new(parents_query, Occur::Should))?;
  child_query_with_random_parent.add_clause(BooleanClause::new(
    random_child_query(random_child_number, random),
    Occur::Should,
  ))?;
  Ok(child_query_with_random_parent.build().into())
}

fn get_random_parent_id(random: &mut impl Rng) -> usize {
  random.random_range(0..AMOUNT_OF_PARENT_DOCS * AMOUNT_OF_SEGMENTS)
}

fn get_random_parent_number(random: &mut impl Rng) -> usize {
  random.random_range(0..AMOUNT_OF_PARENT_DOCS)
}

fn random_child_query(random_child_number: usize, random: &mut impl Rng) -> Query {
  TermQuery::new(Term::from_text(
    "id",
    create_field_value(&[get_random_parent_id(random), random_child_number]),
  ))
  .into()
}

fn get_random_child_number(not_less_than: usize, random: &mut impl Rng) -> usize {
  not_less_than + random.random_range(0..AMOUNT_OF_CHILD_DOCS - not_less_than)
}
