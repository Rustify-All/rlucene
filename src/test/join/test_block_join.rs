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
use crate::core::document::field::Store;
use crate::core::document::field_type::FieldType;
use crate::core::document::fields::Fields;
use crate::core::document::int_point::IntPoint;
use crate::core::document::knn_float_vector_field::KnnFloatVectorField;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::stored_field::StoredField;
use crate::core::document::string_field::StringField;
use crate::core::index::BytesRef;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::log_merge_policy::LogMergePolicy;
use crate::core::index::multi_bits::get_live_docs;
use crate::core::index::multi_terms::get_term_postings_enum_with_flag;
use crate::core::index::no_merge_policy::NoMergePolicy;
use crate::core::index::postings_enum::FREQS;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::search::boolean_clause::{BooleanClause, Occur};
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::collection_statistics::CollectionStatistics;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::field_comparator::FieldComparatorValue;
use crate::core::search::index_searcher::DefaultIndexSearcher;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::query::Query;
use crate::core::search::query::QueryBase;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::{SimScorer, Similarity};
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::term_query::TermQuery;
use crate::core::search::term_statistics::TermStatistics;
use crate::core::search::top_docs::TopDocs;
use crate::core::search::top_field_docs::TopFieldDocs;
use crate::core::search::total_hits::{Relation, TotalHits};
use crate::core::search::weight::Weight;
use crate::core::store::directory::DirEnum;
use crate::core::util::bit_set::BitSet;
use crate::core::util::bits::Bits;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::number::Number;
use crate::join::{
  BitSetProducer, CheckJoinIndex, DiversifyingChildrenFloatKnnVectorQuery,
  ParentChildrenBlockJoinQuery, QueryBitSetProducer, ScoreMode as JoinScoreMode,
  ToChildBlockJoinQuery, ToParentBlockJoinQuery,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::search::random_approximation_query::RandomApproximationQuery;
use crate::test_framework::core::util::lucene_test_case::random_multiplier;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_index_writer_config, new_index_writer_config_with_analyzer,
  new_merge_policy_with_mock_mp, new_searcher, new_searcher_with_similarity,
  new_searcher_with_wrap, new_string_field, new_string_field_binary, new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use crate::test_framework::f64_equals;
use rand::prelude::{IndexedRandom, SliceRandom};
use rand::{Rng, RngExt};
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::{Display, Formatter};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestBlockJoin;

// One resume...
fn make_resume<R: Rng + ?Sized, N: Into<String>, C: Into<String>>(
  random: &mut R,
  name: N,
  country: C,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<Document> {
  let mut resume = Document::new();
  resume.add(new_string_field(
    random,
    "docType",
    "resume",
    Store::No,
    field_types,
  )?);
  resume.add(new_string_field(
    random,
    "name",
    name,
    Store::Yes,
    field_types,
  )?);
  resume.add(new_string_field(
    random,
    "country",
    country,
    Store::No,
    field_types,
  )?);
  Ok(resume)
}

// ... has multiple jobs
fn make_job<R: Rng + ?Sized, S: Into<String>>(
  random: &mut R,
  skill: S,
  year: i32,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<Document> {
  let mut job = Document::new();
  job.add(new_string_field(
    random,
    "skill",
    skill,
    Store::Yes,
    field_types,
  )?);
  job.add(IntPoint::new("year", [year])?);
  job.add(StoredField::from_i32("year", year)?);
  Ok(job)
}

// ... has multiple qualifications
fn make_qualification<R: Rng + ?Sized, S: Into<String>>(
  random: &mut R,
  qualification: S,
  year: i32,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<Document> {
  let mut job = Document::new();
  job.add(new_string_field(
    random,
    "qualification",
    qualification,
    Store::Yes,
    field_types,
  )?);
  job.add(IntPoint::new("year", [year])?);
  job.add(StoredField::from_i32("year", year)?);
  Ok(job)
}

fn make_vector(
  random: &mut impl Rng,
  vector_field: &str,
  childs_parent: &str,
  value: impl Into<Vec<f32>>,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<Document> {
  let mut vector_doc = Document::new();
  vector_doc.add(KnnFloatVectorField::new(vector_field, value)?);
  vector_doc.add(new_string_field(
    random,
    "my_parent_id",
    childs_parent,
    Store::Yes,
    field_types,
  )?);
  Ok(vector_doc)
}

fn make_parent(
  random: &mut impl Rng,
  parent_id: &str,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<Document> {
  let mut parent = Document::new();
  parent.add(new_string_field(
    random,
    "docType",
    "_parent",
    Store::No,
    field_types,
  )?);
  parent.add(new_string_field(
    random,
    "parent_id",
    parent_id,
    Store::Yes,
    field_types,
  )?);
  Ok(parent)
}

#[test]
fn test_empty_child_filter() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = IndexWriterConfig::with_analyzer(MockAnalyzer::new(&mut random))?;
  config.set_merge_policy(NoMergePolicy::default());
  // we don't want to merge - since we rely on certain segment setup
  let w = IndexWriter::new(dir.clone(), config)?;
  let mut field_types = HashMap::new();

  let mut docs = vec![
    make_job(&mut random, "java", 2007, &mut field_types)?,
    make_job(&mut random, "python", 2010, &mut field_types)?,
    make_resume(&mut random, "Lisa", "United Kingdom", &mut field_types)?,
  ];
  w.add_documents(&mut docs)?;

  docs.clear();
  docs.push(make_job(&mut random, "ruby", 2005, &mut field_types)?);
  docs.push(make_job(&mut random, "java", 2006, &mut field_types)?);
  docs.push(make_resume(
    &mut random,
    "Frank",
    "United States",
    &mut field_types,
  )?);
  w.add_documents(docs)?;
  w.commit()?;

  let r = Arc::new(directory_reader::open_from_writer(&w)?);
  w.close()?;
  let s = new_searcher(&mut random, r.clone())?;
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  CheckJoinIndex::check(r.clone(), &parents_filter)?;

  let mut child_query = Builder::new();
  child_query.add_clause(BooleanClause::new(
    TermQuery::new(Term::from_text("skill", "java")),
    Occur::Must,
  ))?;
  child_query.add_clause(BooleanClause::new(
    IntPoint::new_range_query("year", 2006, 2011)?,
    Occur::Must,
  ))?;

  let child_join_query = ToParentBlockJoinQuery::new(
    child_query.clone().build(),
    parents_filter.clone(),
    JoinScoreMode::Avg,
  );

  let mut full_query = Builder::new();
  full_query.add_clause(BooleanClause::new(child_join_query, Occur::Must))?;
  full_query.add_clause(BooleanClause::new(MatchAllDocsQuery::new(), Occur::Must))?;
  let top_docs = s.search(full_query.build(), 2)?;
  assert_eq!(2, top_docs.total_hits.value());
  assert_eq!(
    HashSet::from([Some("Lisa"), Some("Frank")]),
    HashSet::from([
      s.stored_fields()?
        .document(top_docs.score_docs[0].doc)?
        .get("name")?
        .as_deref(),
      s.stored_fields()?
        .document(top_docs.score_docs[1].doc)?
        .get("name")?
        .as_deref(),
    ])
  );

  let children_query = ParentChildrenBlockJoinQuery::new(
    parents_filter.clone(),
    child_query.clone().build(),
    top_docs.score_docs[0].doc,
  );
  let matching_children = s.search(children_query, 1)?;
  assert_eq!(1, matching_children.total_hits.value());
  assert_eq!(
    Some("java"),
    s.stored_fields()?
      .document(matching_children.score_docs[0].doc)?
      .get("skill")?
      .as_deref()
  );

  let children_query = ParentChildrenBlockJoinQuery::new(
    parents_filter,
    child_query.build(),
    top_docs.score_docs[1].doc,
  );
  let matching_children = s.search(children_query, 1)?;
  assert_eq!(1, matching_children.total_hits.value());
  assert_eq!(
    Some("java"),
    s.stored_fields()?
      .document(matching_children.score_docs[0].doc)?
      .get("skill")?
      .as_deref()
  );

  r.close()?;
  dir.close()
}

// A Boolean query can match a resume through either the parent clause or the
// joined child clause. Check the matching children of each parent separately.
#[test]
fn test_bq_should_joined_child() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  let mut docs = vec![
    make_job(&mut random, "java", 2007, &mut field_types)?,
    make_job(&mut random, "python", 2010, &mut field_types)?,
    make_resume(&mut random, "Lisa", "United Kingdom", &mut field_types)?,
  ];
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  docs.push(make_job(&mut random, "ruby", 2005, &mut field_types)?);
  docs.push(make_job(&mut random, "java", 2006, &mut field_types)?);
  docs.push(make_resume(
    &mut random,
    "Frank",
    "United States",
    &mut field_types,
  )?);
  w.add_documents(&mut random, docs)?;

  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r.clone(), false)?;
  // Use the same searcher for the parent query and the per-parent child searches.

  // Create a filter that defines "parent" documents in the index - in this case resumes
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  CheckJoinIndex::check(r.clone(), &parents_filter)?;

  // Define child document criteria (finds an example of relevant work experience)
  let mut child_query = Builder::new();
  child_query.add_clause(BooleanClause::new(
    TermQuery::new(Term::from_text("skill", "java")),
    Occur::Must,
  ))?;
  child_query.add_clause(BooleanClause::new(
    IntPoint::new_range_query("year", 2006, 2011)?,
    Occur::Must,
  ))?;

  // Define parent document criteria (find a resident in the UK)
  let parent_query = TermQuery::new(Term::from_text("country", "United Kingdom"));

  // Wrap the child document query to 'join' any matches
  // up to corresponding parent:
  let child_join_query = ToParentBlockJoinQuery::new(
    child_query.clone().build(),
    parents_filter.clone(),
    JoinScoreMode::Avg,
  );

  // Combine the parent and nested child queries into a single query for a candidate
  let mut full_query = Builder::new();
  full_query.add_clause(BooleanClause::new(parent_query, Occur::Should))?;
  full_query.add_clause(BooleanClause::new(child_join_query, Occur::Should))?;

  let top_docs = s.search(full_query.build(), 2)?;
  assert_eq!(2, top_docs.total_hits.value());
  assert_eq!(
    HashSet::from([Some("Lisa"), Some("Frank")]),
    HashSet::from([
      s.stored_fields()?
        .document(top_docs.score_docs[0].doc)?
        .get("name")?
        .as_deref(),
      s.stored_fields()?
        .document(top_docs.score_docs[1].doc)?
        .get("name")?
        .as_deref(),
    ])
  );

  let children_query = ParentChildrenBlockJoinQuery::new(
    parents_filter.clone(),
    child_query.clone().build(),
    top_docs.score_docs[0].doc,
  );
  let matching_children = s.search(children_query, 1)?;
  assert_eq!(1, matching_children.total_hits.value());
  assert_eq!(
    Some("java"),
    s.stored_fields()?
      .document(matching_children.score_docs[0].doc)?
      .get("skill")?
      .as_deref()
  );

  let children_query = ParentChildrenBlockJoinQuery::new(
    parents_filter,
    child_query.build(),
    top_docs.score_docs[1].doc,
  );
  let matching_children = s.search(children_query, 1)?;
  assert_eq!(1, matching_children.total_hits.value());
  assert_eq!(
    Some("java"),
    s.stored_fields()?
      .document(matching_children.score_docs[0].doc)?
      .get("skill")?
      .as_deref()
  );

  r.close()?;
  dir.close()
}

#[test]
fn test_simple_knn() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  let mut docs = vec![
    make_vector(
      &mut random,
      "vector",
      "parent1",
      [1.0, 2.0, 3.0],
      &mut field_types,
    )?,
    make_vector(
      &mut random,
      "vector",
      "parent1",
      [3.0, 3.0, 3.0],
      &mut field_types,
    )?,
    make_parent(&mut random, "parent1", &mut field_types)?,
  ];
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  docs.push(make_vector(
    &mut random,
    "vector",
    "parent2",
    [0.0, 0.0, 1.0],
    &mut field_types,
  )?);
  docs.push(make_vector(
    &mut random,
    "vector",
    "parent2",
    [1.0, 1.0, 1.0],
    &mut field_types,
  )?);
  docs.push(make_parent(&mut random, "parent2", &mut field_types)?);
  w.add_documents(&mut random, docs)?;

  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r.clone(), false)?;

  // Create a filter that defines "parent" documents in the index
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "_parent")));
  CheckJoinIndex::check(r.clone(), &parents_filter)?;

  let child_knn_join = DiversifyingChildrenFloatKnnVectorQuery::new(
    "vector",
    vec![4.0, 4.0, 4.0],
    None,
    3,
    Some(parents_filter),
  )?;

  let top_docs = s.search(child_knn_join, 5)?;
  assert_eq!(2, top_docs.total_hits.value());
  let child_doc = s.stored_fields()?.document(top_docs.score_docs[0].doc)?;
  assert_eq!(Some("parent1"), child_doc.get("my_parent_id")?.as_deref());
  assert!(f64_equals(
    f64::from(top_docs.score_docs[0].score),
    f64::from(VectorSimilarityFunction::Euclidean.compare_f32(&[4.0, 4.0, 4.0], &[3.0, 3.0, 3.0])?),
    1e-7,
  ));
  let child_doc = s.stored_fields()?.document(top_docs.score_docs[1].doc)?;
  assert_eq!(Some("parent2"), child_doc.get("my_parent_id")?.as_deref());
  r.close()?;
  dir.close()
}

#[test]
fn test_simple() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  let mut docs = vec![
    make_job(&mut random, "java", 2007, &mut field_types)?,
    make_job(&mut random, "python", 2010, &mut field_types)?,
    make_resume(&mut random, "Lisa", "United Kingdom", &mut field_types)?,
  ];
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  docs.push(make_job(&mut random, "ruby", 2005, &mut field_types)?);
  docs.push(make_job(&mut random, "java", 2006, &mut field_types)?);
  docs.push(make_resume(
    &mut random,
    "Frank",
    "United States",
    &mut field_types,
  )?);
  w.add_documents(&mut random, docs)?;

  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r.clone(), false)?;

  // Create a filter that defines "parent" documents in the index - in this case resumes
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  CheckJoinIndex::check(r.clone(), &parents_filter)?;

  // Define child document criteria (finds an example of relevant work experience)
  let mut child_query = Builder::new();
  child_query.add_clause(BooleanClause::new(
    TermQuery::new(Term::from_text("skill", "java")),
    Occur::Must,
  ))?;
  child_query.add_clause(BooleanClause::new(
    IntPoint::new_range_query("year", 2006, 2011)?,
    Occur::Must,
  ))?;

  // Define parent document criteria (find a resident in the UK)
  let parent_query = TermQuery::new(Term::from_text("country", "United Kingdom"));

  // Wrap the child document query to 'join' any matches
  // up to corresponding parent:
  let child_join_query = ToParentBlockJoinQuery::new(
    child_query.clone().build(),
    parents_filter.clone(),
    JoinScoreMode::Avg,
  );

  // Combine the parent and nested child queries into a single query for a candidate
  let mut full_query = Builder::new();
  full_query.add_clause(BooleanClause::new(parent_query.clone(), Occur::Must))?;
  full_query.add_clause(BooleanClause::new(child_join_query, Occur::Must))?;

  CheckHits::check_hit_collector(
    &mut random,
    full_query.clone().build().into(),
    "country",
    &s,
    &[2],
  )?;

  let top_docs = s.search(full_query.build(), 1)?;
  // Only one resume satisfies both the parent and child criteria.
  assert_eq!(1, top_docs.total_hits.value());
  let parent_doc = s.stored_fields()?.document(top_docs.score_docs[0].doc)?;
  assert_eq!(Some("Lisa"), parent_doc.get("name")?.as_deref());

  let children_query = ParentChildrenBlockJoinQuery::new(
    parents_filter.clone(),
    child_query.clone().build(),
    top_docs.score_docs[0].doc,
  );
  let matching_children = s.search(children_query, 1)?;
  assert_eq!(1, matching_children.total_hits.value());
  assert_eq!(
    Some("java"),
    s.stored_fields()?
      .document(matching_children.score_docs[0].doc)?
      .get("skill")?
      .as_deref()
  );

  // Now reverse the direction of the join.

  // Map matching resumes to their children and require a matching job.
  let parent_join_query = ToChildBlockJoinQuery::new(parent_query, parents_filter.clone());
  let mut full_child_query = Builder::new();
  full_child_query.add_clause(BooleanClause::new(parent_join_query, Occur::Must))?;
  full_child_query.add_clause(BooleanClause::new(child_query.build(), Occur::Must))?;

  // Both required clauses now operate on child document IDs.
  let hits = s.search(full_child_query.clone().build(), 10)?;
  assert_eq!(1, hits.total_hits.value());
  let child_doc = s.stored_fields()?.document(hits.score_docs[0].doc)?;
  // Verify the job fields and follow the child back to its resume.
  assert_eq!(Some("java"), child_doc.get("skill")?.as_deref());
  assert_eq!(
    Some(Number::I32(2007)),
    child_doc.get_field("year").unwrap().numeric_value()?
  );
  assert_eq!(
    Some("Lisa"),
    get_parent_doc(&s, &parents_filter, hits.score_docs[0].doc)?
      .get("name")?
      .as_deref()
  );

  // Test with filter on child docs:
  full_child_query.add(
    TermQuery::new(Term::from_text("skill", "foosball")),
    Occur::Filter,
  )?;
  assert_eq!(0, s.count(full_child_query.build())?);

  r.close()?;
  dir.close()
}

fn skill(skill: &str) -> Query {
  TermQuery::new(Term::from_text("skill", skill)).into()
}

#[test]
fn test_simple_filter() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  let mut docs = vec![
    make_job(&mut random, "java", 2007, &mut field_types)?,
    make_job(&mut random, "python", 2010, &mut field_types)?,
  ];
  docs.shuffle(&mut random);
  docs.push(make_resume(
    &mut random,
    "Lisa",
    "United Kingdom",
    &mut field_types,
  )?);

  let mut docs2 = vec![
    make_job(&mut random, "ruby", 2005, &mut field_types)?,
    make_job(&mut random, "java", 2006, &mut field_types)?,
  ];
  docs2.shuffle(&mut random);
  docs2.push(make_resume(
    &mut random,
    "Frank",
    "United States",
    &mut field_types,
  )?);

  add_skillless(&mut random, &w, &mut field_types)?;
  let turn = random.random();
  w.add_documents(&mut random, if turn { &mut docs } else { &mut docs2 })?;

  add_skillless(&mut random, &w, &mut field_types)?;

  w.add_documents(&mut random, if !turn { docs } else { docs2 })?;

  add_skillless(&mut random, &w, &mut field_types)?;

  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r.clone(), false)?;

  // Create a filter that defines "parent" documents in the index - in this case resumes
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  CheckJoinIndex::check(r.clone(), &parents_filter)?;

  // Define child document criteria (finds an example of relevant work experience)
  let mut child_query = Builder::new();
  child_query.add_clause(BooleanClause::new(
    TermQuery::new(Term::from_text("skill", "java")),
    Occur::Must,
  ))?;
  child_query.add_clause(BooleanClause::new(
    IntPoint::new_range_query("year", 2006, 2011)?,
    Occur::Must,
  ))?;

  // Define parent document criteria (find a resident in the UK)
  let parent_query = TermQuery::new(Term::from_text("country", "United Kingdom"));

  // Wrap the child document query to 'join' any matches
  // up to corresponding parent:
  let child_join_query = ToParentBlockJoinQuery::new(
    child_query.build(),
    parents_filter.clone(),
    JoinScoreMode::Avg,
  );

  assert_eq!(
    2,
    s.count(child_join_query.clone())?,
    "no filter - both passed"
  );

  let mut query = Builder::new();
  query.add(child_join_query.clone(), Occur::Must)?.add(
    TermQuery::new(Term::from_text("docType", "resume")),
    Occur::Filter,
  )?;
  let query = query.build();
  assert_eq!(2, s.count(query)?, "dummy filter passes everyone ");
  let mut query = Builder::new();
  query.add(child_join_query.clone(), Occur::Must)?.add(
    TermQuery::new(Term::from_text("docType", "resume")),
    Occur::Filter,
  )?;
  let query = query.build();
  assert_eq!(2, s.count(query)?, "dummy filter passes everyone ");

  // not found test
  let mut query = Builder::new();
  query.add(child_join_query.clone(), Occur::Must)?.add(
    TermQuery::new(Term::from_text("country", "Oz")),
    Occur::Filter,
  )?;
  let query = query.build();
  assert_eq!(0, s.count(query)?, "noone live there");

  // apply the UK filter by the searcher
  let mut query = Builder::new();
  query
    .add(child_join_query.clone(), Occur::Must)?
    .add(parent_query, Occur::Filter)?;
  let query = query.build();
  let uk_only = s.search(query, 1)?;
  assert_eq!(1, uk_only.total_hits.value(), "has filter - single passed");
  assert_eq!(
    Some("Lisa"),
    r.stored_fields()?
      .document(uk_only.score_docs[0].doc)?
      .get("name")?
      .as_deref()
  );

  let mut query = Builder::new();
  query.add(child_join_query, Occur::Must)?.add(
    TermQuery::new(Term::from_text("country", "United States")),
    Occur::Filter,
  )?;
  let query = query.build();
  // looking for US candidates
  let us_then = s.search(query, 1)?;
  assert_eq!(1, us_then.total_hits.value(), "has filter - single passed");
  assert_eq!(
    Some("Frank"),
    r.stored_fields()?
      .document(us_then.score_docs[0].doc)?
      .get("name")?
      .as_deref()
  );

  let us = TermQuery::new(Term::from_text("country", "United States"));
  assert_eq!(
    2,
    s.count(ToChildBlockJoinQuery::new(
      us.clone(),
      parents_filter.clone()
    ))?,
    "@ US we have java and ruby"
  );

  let mut query = Builder::new();
  query
    .add(
      ToChildBlockJoinQuery::new(us.clone(), parents_filter.clone()),
      Occur::Must,
    )?
    .add(skill("java"), Occur::Filter)?;
  let query = query.build();
  assert_eq!(1, s.count(query)?, "java skills in US");

  let mut ruby_python = Builder::new();
  ruby_python.add(
    TermQuery::new(Term::from_text("skill", "ruby")),
    Occur::Should,
  )?;
  ruby_python.add(
    TermQuery::new(Term::from_text("skill", "python")),
    Occur::Should,
  )?;
  let mut query = Builder::new();
  query
    .add(ToChildBlockJoinQuery::new(us, parents_filter), Occur::Must)?
    .add(ruby_python.build(), Occur::Filter)?;
  let query = query.build();
  assert_eq!(1, s.count(query)?, "ruby skills in US");

  r.close()?;
  dir.close()
}

fn add_skillless(
  random: &mut impl Rng,
  w: &RandomIndexWriter<DirEnum>,
  field_types: &mut HashMap<String, FieldType>,
) -> Result<()> {
  if random.random() {
    let country = if random.random() {
      "United Kingdom"
    } else {
      "United States"
    };
    let resume = make_resume(random, "Skillless", country, field_types)?;
    w.add_document(random, resume)?;
  }
  Ok(())
}

fn get_parent_doc<IRC: IndexReaderContext + 'static>(
  searcher: &DefaultIndexSearcher<IRC>,
  parents: &impl BitSetProducer,
  child_doc_id: i32,
) -> Result<Document>
where
  DefaultIndexSearcher<IRC>: Sync,
{
  let leaves = searcher.get_leaf_contexts()?;
  let sub_index = ReaderUtil::sub_index_with_leaves(child_doc_id, leaves);
  let leaf = &leaves[sub_index];
  let bits = parents.get_bit_set(leaf, searcher)?.unwrap();
  leaf
    .reader()
    .stored_fields()?
    .document(bits.next_set_bit((child_doc_id - leaf.doc_base as i32) as usize) as i32)
}

#[test]
fn test_boost_bug() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let r = w.get_reader(&mut random)?;
  w.close(&mut random)?;
  let s = new_searcher(&mut random, r)?;

  let q = ToParentBlockJoinQuery::new(
    MatchNoDocsQuery::new(),
    QueryBitSetProducer::new(MatchAllDocsQuery::new()),
    JoinScoreMode::Avg,
  );
  QueryUtils::check_from_searcher(&mut random, q.clone(), &s)?;
  s.search(q.clone(), 10)?;
  let mut bq_b = Builder::new();
  bq_b.add(q, Occur::Must)?;
  let bq = bq_b.build();
  s.search(BoostQuery::new(bq, 2.0)?, 10)?;
  s.get_index_reader().close()?;
  dir.close()
}

fn get_random_fields<R: Rng + ?Sized>(random: &mut R, max_unique_values: i32) -> Vec<Vec<String>> {
  let mut fields = vec![Vec::new(); TestUtil::next_int(random, 2, 4) as usize];
  for (field_id, values) in fields.iter_mut().enumerate() {
    let value_count = if field_id == 0 {
      2
    } else {
      TestUtil::next_int(random, 1, max_unique_values)
    };

    values.reserve_exact(value_count as usize);
    for _ in 0..value_count {
      values.push(TestUtil::random_realistic_unicode_string(random));
      // values.push(TestUtil::random_simple_string(random));
    }
  }

  fields
}

fn random_parent_term<R: Rng + ?Sized>(random: &mut R, values: &[String]) -> Term {
  Term::from_text("parent0", &values[random.random_range(0..values.len())])
}

fn random_child_term<R: Rng + ?Sized>(random: &mut R, values: &[String]) -> Term {
  Term::from_text("child0", &values[random.random_range(0..values.len())])
}

fn get_random_sort<R: Rng + ?Sized>(
  random: &mut R,
  prefix: &str,
  num_fields: usize,
) -> Result<Sort> {
  let mut sort_fields = Vec::new();
  // TODO: sometimes sort by score; problem is scores are
  // not comparable across the two indices
  // sort_fields.push(SortField::get_field_score()?);
  if random.random() {
    sort_fields.push(SortField::with_reverse(
      Some(format!("{prefix}{}", random.random_range(0..num_fields))),
      SortFieldType::String,
      random.random(),
    )?);
  } else if random.random() {
    sort_fields.push(SortField::with_reverse(
      Some(format!("{prefix}{}", random.random_range(0..num_fields))),
      SortFieldType::String,
      random.random(),
    )?);
    sort_fields.push(SortField::with_reverse(
      Some(format!("{prefix}{}", random.random_range(0..num_fields))),
      SortFieldType::String,
      random.random(),
    )?);
  }
  // Break ties:
  sort_fields.push(SortField::new(
    Some(format!("{prefix}ID")),
    SortFieldType::Int,
  )?);
  Sort::with_fields(sort_fields)
}

#[test]
fn test_random() -> Result<()> {
  let mut random = random();
  let verbose = cfg!(feature = "test_log_verbose");
  let mut field_types = HashMap::new();

  // Build a block index for joins in both directions and a reference index
  // that copies the parent fields into every child. The latter can answer
  // the same queries without a join.
  let dir = new_directory_shared(&mut random)?;
  let join_dir = new_directory_shared(&mut random)?;

  let max_num_children_per_parent = 20;
  let num_parent_docs = TestUtil::next_int(
    &mut random,
    10 * random_multiplier(),
    30 * random_multiplier(),
  );
  // let num_parent_docs = 30;

  // Values for parent fields:
  let parent_fields = get_random_fields(&mut random, num_parent_docs / 2);
  // Values for child fields:
  let child_fields = get_random_fields(&mut random, num_parent_docs);

  let do_deletes = random.random::<bool>();
  let mut to_delete = Vec::new();

  // TODO: parallel star join, nested join cases too!
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut join_iwc = new_index_writer_config(&mut random)?;
  join_iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let join_w = RandomIndexWriter::with_config(&mut random, join_dir.clone(), join_iwc);
  for parent_doc_id in 0..num_parent_docs {
    let mut parent_doc = Document::new();
    let mut parent_join_doc = Document::new();
    parent_doc.add(StoredField::from_i32("parentID", parent_doc_id)?);
    parent_join_doc.add(StoredField::from_i32("parentID", parent_doc_id)?);
    parent_join_doc.add(new_string_field(
      &mut random,
      "isParent",
      "x",
      Store::No,
      &mut field_types,
    )?);
    parent_doc.add(NumericDocValuesField::new(
      "parentID",
      i64::from(parent_doc_id),
    ));
    parent_join_doc.add(NumericDocValuesField::new(
      "parentID",
      i64::from(parent_doc_id),
    ));
    parent_join_doc.add(new_string_field(
      &mut random,
      "isParent",
      "x",
      Store::No,
      &mut field_types,
    )?);
    for (field, values) in parent_fields.iter().enumerate() {
      if random.random::<f64>() < 0.9 {
        let s = &values[random.random_range(0..values.len())];
        let name = format!("parent{field}");
        let f = new_string_field(&mut random, &name, s, Store::No, &mut field_types)?;
        parent_doc.add(Field::from_string(
          name.clone(),
          s.as_str(),
          f.field_type().clone(),
        )?);
        parent_join_doc.add(f);

        let bytes = BytesRef::<Vec<u8>>::from_string(s);
        parent_doc.add(SortedDocValuesField::new(name.clone(), bytes.clone()));
        parent_join_doc.add(SortedDocValuesField::new(name, bytes));
      }
    }

    if do_deletes {
      parent_doc.add(IntPoint::new("blockID", [parent_doc_id])?);
      parent_join_doc.add(IntPoint::new("blockID", [parent_doc_id])?);
    }

    let mut join_docs = Vec::new();

    if verbose {
      let mut sb = format!("parentID={}", parent_doc.get("parentID")?.unwrap());
      for field_id in 0..parent_fields.len() {
        if let Some(s) = parent_doc.get(&format!("parent{field_id}"))? {
          sb.push_str(&format!(" parent{field_id}={s}"));
        }
      }
      println!("  {sb}");
    }

    let num_child_docs = TestUtil::next_int(&mut random, 1, max_num_children_per_parent);
    for child_doc_id in 0..num_child_docs {
      // Denormalize: copy all parent fields into child doc:
      let mut child_doc = TestUtil::clone_document(&parent_doc)?;
      join_docs.push(Document::new());
      let join_child_doc = join_docs.last_mut().unwrap();

      child_doc.add(StoredField::from_i32("childID", child_doc_id)?);
      join_child_doc.add(StoredField::from_i32("childID", child_doc_id)?);
      child_doc.add(NumericDocValuesField::new(
        "childID",
        i64::from(child_doc_id),
      ));
      join_child_doc.add(NumericDocValuesField::new(
        "childID",
        i64::from(child_doc_id),
      ));

      for (child_field_id, values) in child_fields.iter().enumerate() {
        if random.random::<f64>() < 0.9 {
          let s = &values[random.random_range(0..values.len())];
          let name = format!("child{child_field_id}");
          let f = new_string_field(&mut random, &name, s, Store::No, &mut field_types)?;
          child_doc.add(Field::from_string(
            name.clone(),
            s.as_str(),
            f.field_type().clone(),
          )?);
          join_child_doc.add(f);

          let bytes = BytesRef::<Vec<u8>>::from_string(s);
          child_doc.add(SortedDocValuesField::new(name.clone(), bytes.clone()));
          join_child_doc.add(SortedDocValuesField::new(name, bytes));
        }
      }

      if verbose {
        let mut sb = format!("childID={}", join_child_doc.get("childID")?.unwrap());
        for field_id in 0..child_fields.len() {
          if let Some(s) = join_child_doc.get(&format!("child{field_id}"))? {
            sb.push_str(&format!(" child{field_id}={s}"));
          }
        }
        println!("    {sb}");
      }

      if do_deletes {
        join_child_doc.add(IntPoint::new("blockID", [parent_doc_id])?);
      }

      w.add_document(&mut random, child_doc)?;
    }

    // Parent last:
    join_docs.push(parent_join_doc);
    join_w.add_documents(&mut random, join_docs)?;

    if do_deletes && random.random_range(0..30) == 7 {
      to_delete.push(parent_doc_id);
    }
  }

  if !to_delete.is_empty() {
    let query = Query::from(IntPoint::new_set_query("blockID", to_delete)?);
    w.delete_documents_with_queries(&mut random, vec![query.clone()])?;
    join_w.delete_documents_with_queries(&mut random, vec![query])?;
  }

  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let join_r = Arc::new(join_w.get_reader(&mut random)?);
  join_w.close(&mut random)?;

  if verbose {
    println!("TEST: reader={r}");
    println!("TEST: joinReader={join_r}");

    let live_docs = get_live_docs(join_r.clone())?;
    for doc_idx in 0..join_r.max_doc()? {
      let doc = join_r.stored_fields()?.document(doc_idx)?;
      let deleted = match &live_docs {
        Some(live_docs) => !live_docs.get(doc_idx as usize)?,
        None => false,
      };
      println!("  docID={doc_idx} doc={doc} deleted?={deleted}");
    }
    let mut parents = get_term_postings_enum_with_flag(
      join_r.clone(),
      "isParent",
      &BytesRef::from_string("x"),
      i32::from(FREQS),
    )?
    .unwrap();
    println!("parent docIDs:");
    while parents.next_doc()? != NO_MORE_DOCS {
      println!("  {}", parents.doc_id());
    }
  }

  let s = new_searcher_with_wrap(&mut random, r.clone(), false)?;

  let join_s = new_searcher(&mut random, join_r.clone())?;

  let parents_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("isParent", "x")));
  CheckJoinIndex::check(join_s.get_index_reader().clone(), &parents_filter)?;

  let iters = 200 * random_multiplier();

  for iter in 0..iters {
    if verbose {
      println!("TEST: iter={} of {iters}", 1 + iter);
    }

    let mut child_query: Query = if random.random_range(0..3) == 2 {
      let child_field_id = random.random_range(0..child_fields.len());
      let values = &child_fields[child_field_id];
      TermQuery::new(Term::from_text(
        format!("child{child_field_id}"),
        &values[random.random_range(0..values.len())],
      ))
      .into()
    } else if random.random_range(0..3) == 2 {
      let mut bq = Builder::new();
      let num_clauses = TestUtil::next_int(&mut random, 2, 4);
      let mut did_must = false;
      for _ in 0..num_clauses {
        let clause;
        let occur;
        if !did_must && random.random() {
          occur = if random.random() {
            Occur::Must
          } else {
            Occur::MustNot
          };
          clause = TermQuery::new(random_child_term(&mut random, &child_fields[0]));
          did_must = true;
        } else {
          occur = Occur::Should;
          let child_field_id = TestUtil::next_usize(&mut random, 1, child_fields.len() - 1);
          let values = &child_fields[child_field_id];
          clause = TermQuery::new(Term::from_text(
            format!("child{child_field_id}"),
            &values[random.random_range(0..values.len())],
          ));
        }
        bq.add(clause, occur)?;
      }
      bq.build().into()
    } else {
      let mut bq = Builder::new();

      bq.add(
        TermQuery::new(random_child_term(&mut random, &child_fields[0])),
        Occur::Must,
      )?;
      let child_field_id = TestUtil::next_usize(&mut random, 1, child_fields.len() - 1);
      let values = &child_fields[child_field_id];
      bq.add(
        TermQuery::new(Term::from_text(
          format!("child{child_field_id}"),
          &values[random.random_range(0..values.len())],
        )),
        if random.random() {
          Occur::Must
        } else {
          Occur::MustNot
        },
      )?;
      bq.build().into()
    };
    if random.random() {
      child_query = RandomApproximationQuery::new(child_query, &mut random).into();
    }

    let agg = *JoinScoreMode::values().choose(&mut random).unwrap();
    let child_join_query =
      ToParentBlockJoinQuery::new(child_query.clone(), parents_filter.clone(), agg);

    // To run against the block-join index:
    let parent_join_query: Query;

    // Run the equivalent query directly against the denormalized index
    // to check the results of the block join.
    let parent_query: Query;

    if random.random() {
      parent_query = child_query.clone();
      parent_join_query = child_join_query.clone().into();
    } else {
      // AND parent field w/ child field
      let mut bq = Builder::new();
      let parent_term = random_parent_term(&mut random, &parent_fields[0]);
      if random.random() {
        bq.add(child_join_query.clone(), Occur::Must)?;
        bq.add(TermQuery::new(parent_term.clone()), Occur::Must)?;
      } else {
        bq.add(TermQuery::new(parent_term.clone()), Occur::Must)?;
        bq.add(child_join_query.clone(), Occur::Must)?;
      }

      let mut bq2 = Builder::new();
      if random.random() {
        bq2.add(child_query.clone(), Occur::Must)?;
        bq2.add(TermQuery::new(parent_term), Occur::Must)?;
      } else {
        bq2.add(TermQuery::new(parent_term), Occur::Must)?;
        bq2.add(child_query.clone(), Occur::Must)?;
      }
      parent_join_query = bq.build().into();
      parent_query = bq2.build().into();
    }

    let parent_sort = get_random_sort(&mut random, "parent", parent_fields.len())?;
    let child_sort = get_random_sort(&mut random, "child", child_fields.len())?;

    if verbose {
      println!(
        "\nTEST: query={} joinQuery={} parentSort={parent_sort} childSort={child_sort}",
        parent_query.to_string("")?,
        parent_join_query.to_string("")?
      );
    }

    // Merge both sorts:
    let mut sort_fields = parent_sort.get_sort().to_vec();
    sort_fields.extend_from_slice(child_sort.get_sort());
    let parent_and_child_sort = Sort::with_fields(sort_fields)?;

    let results = s.search_with_sort(
      parent_query,
      r.num_docs()? as usize,
      parent_and_child_sort.clone(),
    )?;

    if verbose {
      println!(
        "\nTEST: normal index gets {} hits; sort={parent_and_child_sort}",
        results.base.total_hits.value()
      );
      let hits = &results.base.score_docs;
      for hit in hits {
        let doc = s.stored_fields()?.document(hit.doc())?;
        // println!("  score={} parentID={} childID={} (docID={})", hit.score_doc().score, ...);
        println!(
          "  parentID={} childID={} (docID={})",
          doc.get("parentID")?.unwrap(),
          doc.get("childID")?.unwrap(),
          hit.doc()
        );
        let fd = hit.as_field().unwrap();
        print!("    {} sort values: ", fd.fields.len());
        for o in &fd.fields {
          match o {
            FieldComparatorValue::TermVal(value) => print!("{} ", value.utf8_to_string()?),
            FieldComparatorValue::Missing => print!("null "),
            FieldComparatorValue::Int(value) => print!("{value} "),
            FieldComparatorValue::Long(value) => print!("{value} "),
            FieldComparatorValue::Float(value) => print!("{value} "),
            FieldComparatorValue::Double(value) => print!("{value} "),
          }
        }
        println!();
      }
    }

    let joined_results = join_s.search(parent_join_query, num_parent_docs as usize)?;
    let mut join_results = BTreeMap::new();
    for parent_hit in &joined_results.score_docs {
      let children_query = ParentChildrenBlockJoinQuery::new(
        parents_filter.clone(),
        child_query.clone(),
        parent_hit.doc,
      );
      let child_top_docs = join_s.search_with_sort(
        children_query,
        max_num_children_per_parent as usize,
        child_sort.clone(),
      )?;
      let parent_doc = join_s.stored_fields()?.document(parent_hit.doc)?;
      join_results.insert(
        parent_doc.get("parentID")?.unwrap().parse::<i32>().unwrap(),
        child_top_docs,
      );
    }

    let hits_per_group = TestUtil::next_int(&mut random, 1, 20);
    // let hits_per_group = 100;

    if verbose {
      println!(
        "\nTEST: block join index gets {} groups; hitsPerGroup={hits_per_group}",
        join_results.len()
      );
      for (parent_id, group) in &join_results {
        println!("  group parentID={parent_id} (docID={parent_id})");
        for child_hit in &group.base.score_docs {
          let doc = join_s.stored_fields()?.document(child_hit.doc())?;
          // println!("    score={} childID={} (docID={})", child_hit.score_doc().score, ...);
          println!(
            "    childID={} child0={} (docID={})",
            doc.get("childID")?.unwrap(),
            doc.get("child0")?.as_deref().unwrap_or("null"),
            child_hit.doc()
          );
        }
      }
    }

    if results.base.total_hits.value() == 0 {
      assert_eq!(0, join_results.len());
    } else {
      compare_hits(r.as_ref(), join_r.as_ref(), &results, &join_results)?;
      let b = join_s.search(child_join_query.clone(), 10)?;
      for hit in &b.score_docs {
        let explanation = join_s.explain(child_join_query.clone(), hit.doc)?;
        let document = join_s.stored_fields()?.document(hit.doc - 1)?;
        let child_id = document.get("childID")?.unwrap().parse::<i32>().unwrap();
        assert!(explanation.is_match());
        assert_eq!(
          f64::from(hit.score),
          explanation.get_value().to_f64().unwrap()
        );
        #[allow(clippy::regex_creation_in_loops)]
        let m = Regex::new(
          r"^Score based on ([0-9]+) child docs in range from ([0-9]+) to ([0-9]+), using score mode (None|Avg|Min|Max|Total)$"
        ).unwrap().captures(explanation.get_description());
        assert!(m.is_some(), "Block Join description not matches");
        let m = m.unwrap();
        assert!(
          m[1].parse::<i32>().unwrap() > 0,
          "Matched children not positive"
        );
        assert_eq!(
          hit.doc - 1 - child_id,
          m[2].parse::<i32>().unwrap(),
          "Wrong child range start"
        );
        assert_eq!(
          hit.doc - 1,
          m[3].parse::<i32>().unwrap(),
          "Wrong child range end"
        );
        let mut child_weight_explanation = &explanation.get_details()[0];
        if child_weight_explanation.get_description() == "sum of:" {
          child_weight_explanation = &child_weight_explanation.get_details()[0];
        }
        if agg == JoinScoreMode::None {
          assert!(
            child_weight_explanation
              .get_description()
              .starts_with("ConstantScore("),
            "Wrong child weight description"
          );
        } else {
          assert!(
            child_weight_explanation
              .get_description()
              .starts_with("weight(child"),
            "Wrong child weight description"
          );
        }
      }
    }

    // Test joining in the opposite direction (parent to
    // child):

    // Get random query against parent documents:
    let parent_query2: Query = if random.random_range(0..3) == 2 {
      let field_id = random.random_range(0..parent_fields.len());
      let values = &parent_fields[field_id];
      TermQuery::new(Term::from_text(
        format!("parent{field_id}"),
        &values[random.random_range(0..values.len())],
      ))
      .into()
    } else if random.random_range(0..3) == 2 {
      let mut bq = Builder::new();
      let num_clauses = TestUtil::next_int(&mut random, 2, 4);
      let mut did_must = false;
      for _ in 0..num_clauses {
        let clause;
        let occur;
        if !did_must && random.random() {
          occur = if random.random() {
            Occur::Must
          } else {
            Occur::MustNot
          };
          clause = TermQuery::new(random_parent_term(&mut random, &parent_fields[0]));
          did_must = true;
        } else {
          occur = Occur::Should;
          let field_id = TestUtil::next_usize(&mut random, 1, parent_fields.len() - 1);
          let values = &parent_fields[field_id];
          clause = TermQuery::new(Term::from_text(
            format!("parent{field_id}"),
            &values[random.random_range(0..values.len())],
          ));
        }
        bq.add(clause, occur)?;
      }
      bq.build().into()
    } else {
      let mut bq = Builder::new();

      bq.add(
        TermQuery::new(random_parent_term(&mut random, &parent_fields[0])),
        Occur::Must,
      )?;
      let field_id = TestUtil::next_usize(&mut random, 1, parent_fields.len() - 1);
      let values = &parent_fields[field_id];
      bq.add(
        TermQuery::new(Term::from_text(
          format!("parent{field_id}"),
          &values[random.random_range(0..values.len())],
        )),
        if random.random() {
          Occur::Must
        } else {
          Occur::MustNot
        },
      )?;
      bq.build().into()
    };

    if verbose {
      println!(
        "\nTEST: top down: parentQuery2={}",
        parent_query2.to_string("")?
      );
    }

    // Maps parent query to child docs:
    let parent_join_query2 =
      ToChildBlockJoinQuery::new(parent_query2.clone(), parents_filter.clone());

    // To run against the block-join index:
    let child_join_query2: Query;

    // Run the equivalent query directly against the denormalized index
    // to check the results of the block join.
    let child_query2: Query;

    if random.random() {
      child_query2 = parent_query2;
      child_join_query2 = parent_join_query2.into();
    } else {
      let child_term = random_child_term(&mut random, &child_fields[0]);
      if random.random() {
        // filtered case
        let mut bq = Builder::new();
        bq.add(parent_join_query2, Occur::Must)?
          .add(TermQuery::new(child_term.clone()), Occur::Filter)?;
        child_join_query2 = bq.build().into();
      } else {
        // AND child field w/ parent query:
        let mut bq = Builder::new();
        if random.random() {
          bq.add(parent_join_query2, Occur::Must)?;
          bq.add(TermQuery::new(child_term.clone()), Occur::Must)?;
        } else {
          bq.add(TermQuery::new(child_term.clone()), Occur::Must)?;
          bq.add(parent_join_query2, Occur::Must)?;
        }
        child_join_query2 = bq.build().into();
      }

      if random.random() {
        // filtered case
        let mut bq = Builder::new();
        bq.add(parent_query2, Occur::Must)?
          .add(TermQuery::new(child_term), Occur::Filter)?;
        child_query2 = bq.build().into();
      } else {
        let mut bq2 = Builder::new();
        if random.random() {
          bq2.add(parent_query2, Occur::Must)?;
          bq2.add(TermQuery::new(child_term), Occur::Must)?;
        } else {
          bq2.add(TermQuery::new(child_term), Occur::Must)?;
          bq2.add(parent_query2, Occur::Must)?;
        }
        child_query2 = bq2.build().into();
      }
    }

    let child_sort2 = get_random_sort(&mut random, "child", child_fields.len())?;

    // Search denormalized index:
    if verbose {
      println!(
        "TEST: run top down query={} sort={child_sort2}",
        child_query2.to_string("")?
      );
    }
    let results2 = s.search_with_sort(child_query2, r.num_docs()? as usize, child_sort2.clone())?;
    if verbose {
      println!("  {} totalHits:", results2.base.total_hits.value());
      for sd in &results2.base.score_docs {
        let doc = s.stored_fields()?.document(sd.doc())?;
        println!(
          "  childID={} parentID={} docID={}",
          doc.get("childID")?.unwrap(),
          doc.get("parentID")?.unwrap(),
          sd.doc()
        );
      }
    }

    // Search join index:
    if verbose {
      println!(
        "TEST: run top down join query={} sort={child_sort2}",
        child_join_query2.to_string("")?
      );
    }
    let join_results2 =
      join_s.search_with_sort(child_join_query2, join_r.num_docs()? as usize, child_sort2)?;
    if verbose {
      println!("  {} totalHits:", join_results2.base.total_hits.value());
      for sd in &join_results2.base.score_docs {
        let doc = join_s.stored_fields()?.document(sd.doc())?;
        let parent_doc = get_parent_doc(&join_s, &parents_filter, sd.doc())?;
        println!(
          "  childID={} parentID={} docID={}",
          doc.get("childID")?.unwrap(),
          parent_doc.get("parentID")?.unwrap(),
          sd.doc()
        );
      }
    }

    compare_child_hits(r.as_ref(), join_r.as_ref(), &results2, &join_results2)?;
  }

  r.close()?;
  join_r.close()?;
  dir.close()?;
  join_dir.close()
}

fn compare_child_hits(
  r: &impl IndexReader,
  join_r: &impl IndexReader,
  results: &TopFieldDocs,
  join_results: &TopFieldDocs,
) -> Result<()> {
  let results = &results.base;
  let join_results = &join_results.base;
  assert_eq!(results.total_hits.value(), join_results.total_hits.value());
  assert_eq!(results.score_docs.len(), join_results.score_docs.len());
  for (hit_count, hit) in results.score_docs.iter().enumerate() {
    let join_hit = &join_results.score_docs[hit_count];
    let doc1 = r.stored_fields()?.document(hit.doc())?;
    let doc2 = join_r.stored_fields()?.document(join_hit.doc())?;
    assert_eq!(
      doc1.get("childID")?,
      doc2.get("childID")?,
      "hit {hit_count} differs"
    );
    // don't compare scores -- they are expected to differ

    let hit = hit.as_field();
    assert!(hit.is_some());
    let join_hit = join_hit.as_field();
    assert!(join_hit.is_some());

    let hit0 = hit.unwrap();
    let join_hit0 = join_hit.unwrap();
    assert_eq!(hit0.fields, join_hit0.fields);
  }
  Ok(())
}

fn compare_hits(
  r: &impl IndexReader,
  join_r: &impl IndexReader,
  control_hits: &TopFieldDocs,
  join_results: &BTreeMap<i32, TopFieldDocs>,
) -> Result<()> {
  let mut current_parent_id = -1;
  let mut child_hit_slot = 0;
  let empty = TopDocs::new(TotalHits::new(0, Relation::EqualTo), []);
  let mut child_hits = &empty;
  for control_hit in &control_hits.base.score_docs {
    let control_doc = r.stored_fields()?.document(control_hit.doc())?;
    let parent_id = control_doc
      .get("parentID")?
      .unwrap()
      .parse::<i32>()
      .unwrap();
    if parent_id != current_parent_id {
      assert_eq!(child_hit_slot, child_hits.score_docs.len());
      current_parent_id = parent_id;
      child_hit_slot = 0;
      child_hits = &join_results[&parent_id].base;
    }

    let control_child_id = control_doc.get("childID")?;
    let mut stored_fields = join_r.stored_fields()?;
    let slot = child_hit_slot;
    child_hit_slot += 1;
    let child_doc = stored_fields.document(child_hits.score_docs[slot].doc())?;
    let child_id = child_doc.get("childID")?;
    assert_eq!(control_child_id, child_id);
  }
  Ok(())
}

#[test]
fn test_multi_child_types() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  let docs = vec![
    make_job(&mut random, "java", 2007, &mut field_types)?,
    make_job(&mut random, "python", 2010, &mut field_types)?,
    make_qualification(&mut random, "maths", 1999, &mut field_types)?,
    make_resume(&mut random, "Lisa", "United Kingdom", &mut field_types)?,
  ];
  w.add_documents(&mut random, docs)?;

  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r.clone(), false)?;

  // Create a filter that defines "parent" documents in the index - in this case resumes
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  CheckJoinIndex::check(s.get_index_reader().clone(), &parents_filter)?;

  // Define child document criteria (finds an example of relevant work experience)
  let mut child_job_query = Builder::new();
  child_job_query.add_clause(BooleanClause::new(
    TermQuery::new(Term::from_text("skill", "java")),
    Occur::Must,
  ))?;
  child_job_query.add_clause(BooleanClause::new(
    IntPoint::new_range_query("year", 2006, 2011)?,
    Occur::Must,
  ))?;

  let mut child_qualification_query = Builder::new();
  child_qualification_query.add_clause(BooleanClause::new(
    TermQuery::new(Term::from_text("qualification", "maths")),
    Occur::Must,
  ))?;
  child_qualification_query.add_clause(BooleanClause::new(
    IntPoint::new_range_query("year", 1980, 2000)?,
    Occur::Must,
  ))?;

  // Define parent document criteria (find a resident in the UK)
  let parent_query = TermQuery::new(Term::from_text("country", "United Kingdom"));

  // Wrap the child document query to 'join' any matches
  // up to corresponding parent:
  let child_job_join_query = ToParentBlockJoinQuery::new(
    child_job_query.clone().build(),
    parents_filter.clone(),
    JoinScoreMode::Avg,
  );
  let child_qualification_join_query = ToParentBlockJoinQuery::new(
    child_qualification_query.clone().build(),
    parents_filter.clone(),
    JoinScoreMode::Avg,
  );

  // Combine the parent and nested child queries into a single query for a candidate
  let mut full_query = Builder::new();
  full_query.add_clause(BooleanClause::new(parent_query, Occur::Must))?;
  full_query.add_clause(BooleanClause::new(child_job_join_query, Occur::Must))?;
  full_query.add_clause(BooleanClause::new(
    child_qualification_join_query,
    Occur::Must,
  ))?;

  let top_docs = s.search(full_query.build(), 10)?;
  assert_eq!(1, top_docs.total_hits.value());
  let parent_doc = s.stored_fields()?.document(top_docs.score_docs[0].doc)?;
  assert_eq!(Some("Lisa"), parent_doc.get("name")?.as_deref());

  let children_query = ParentChildrenBlockJoinQuery::new(
    parents_filter.clone(),
    child_job_query.build(),
    top_docs.score_docs[0].doc,
  );
  let matching_children = s.search(children_query, 1)?;
  assert_eq!(1, matching_children.total_hits.value());
  assert_eq!(
    Some("java"),
    s.stored_fields()?
      .document(matching_children.score_docs[0].doc)?
      .get("skill")?
      .as_deref()
  );

  let children_query = ParentChildrenBlockJoinQuery::new(
    parents_filter,
    child_qualification_query.build(),
    top_docs.score_docs[0].doc,
  );
  let matching_children = s.search(children_query, 1)?;
  assert_eq!(1, matching_children.total_hits.value());
  assert_eq!(
    Some("maths"),
    s.stored_fields()?
      .document(matching_children.score_docs[0].doc)?
      .get("qualification")?
      .as_deref()
  );

  r.close()?;
  dir.close()
}

#[test]
fn test_advance_single_parent_single_child() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();
  let mut child_doc = Document::new();
  child_doc.add(new_string_field(
    &mut random,
    "child",
    "1",
    Store::No,
    &mut field_types,
  )?);
  let mut parent_doc = Document::new();
  parent_doc.add(new_string_field(
    &mut random,
    "parent",
    "1",
    Store::No,
    &mut field_types,
  )?);
  w.add_documents(&mut random, [child_doc, parent_doc])?;
  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;
  let tq = TermQuery::new(Term::from_text("child", "1"));
  let parent_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("parent", "1")));
  CheckJoinIndex::check(s.get_index_reader().clone(), &parent_filter)?;

  let q = ToParentBlockJoinQuery::new(tq, parent_filter, JoinScoreMode::Avg);
  let weight = s.create_weight(s.rewrite(q)?, ScoreMode::Complete, 1.0)?;
  let mut sc = weight.scorer(&s.get_leaf_contexts()?[0], &s)?.unwrap();
  assert_eq!(1, sc.advance(1)?);
  r.close()?;
  dir.close()
}

#[test]
fn test_advance_single_parent_no_child() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc.set_merge_policy(LogMergePolicy::log_doc());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();
  let mut parent_doc = Document::new();
  parent_doc.add(new_string_field(
    &mut random,
    "parent",
    "1",
    Store::No,
    &mut field_types,
  )?);
  parent_doc.add(new_string_field(
    &mut random,
    "isparent",
    "yes",
    Store::No,
    &mut field_types,
  )?);
  w.add_documents(&mut random, [parent_doc])?;

  // Give the second parent a matching child so advance can skip the childless first block.
  let mut parent_doc = Document::new();
  parent_doc.add(new_string_field(
    &mut random,
    "parent",
    "2",
    Store::No,
    &mut field_types,
  )?);
  parent_doc.add(new_string_field(
    &mut random,
    "isparent",
    "yes",
    Store::No,
    &mut field_types,
  )?);
  let mut child_doc = Document::new();
  child_doc.add(new_string_field(
    &mut random,
    "child",
    "2",
    Store::No,
    &mut field_types,
  )?);
  w.add_documents(&mut random, [child_doc, parent_doc])?;

  // Need single seg:
  w.force_merge(&mut random, 1)?;
  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;
  let tq = TermQuery::new(Term::from_text("child", "2"));
  let parent_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("isparent", "yes")));
  CheckJoinIndex::check(s.get_index_reader().clone(), &parent_filter)?;

  let q = ToParentBlockJoinQuery::new(tq, parent_filter, JoinScoreMode::Avg);
  let weight = s.create_weight(s.rewrite(q)?, ScoreMode::Complete, 1.0)?;
  let mut sc = weight.scorer(&s.get_leaf_contexts()?[0], &s)?.unwrap();
  assert_eq!(2, sc.advance(0)?);
  r.close()?;
  dir.close()
}

// LUCENE-4968
#[test]
fn test_child_query_never_matches() -> Result<()> {
  let mut random = random();
  let d = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, d.clone(), iwc);
  let mut field_types = HashMap::new();
  let mut parent = Document::new();
  parent.add(StoredField::from_string("parentID", "0")?);
  parent.add(SortedDocValuesField::new(
    "parentID",
    BytesRef::from_string("0"),
  ));
  parent.add(new_text_field(
    &mut random,
    "parentText",
    "text",
    Store::No,
    &mut field_types,
  )?);
  parent.add(new_string_field(
    &mut random,
    "isParent",
    "yes",
    Store::No,
    &mut field_types,
  )?);

  let mut docs = Vec::new();

  let child = Document::new();
  docs.push(child);
  let child = &mut docs[0];
  child.add(StoredField::from_string("childID", "0")?);
  child.add(new_text_field(
    &mut random,
    "childText",
    "text",
    Store::No,
    &mut field_types,
  )?);

  // parent last:
  docs.push(parent);
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();

  let mut parent = Document::new();
  parent.add(new_text_field(
    &mut random,
    "parentText",
    "text",
    Store::No,
    &mut field_types,
  )?);
  parent.add(new_string_field(
    &mut random,
    "isParent",
    "yes",
    Store::No,
    &mut field_types,
  )?);
  parent.add(StoredField::from_string("parentID", "1")?);
  parent.add(SortedDocValuesField::new(
    "parentID",
    BytesRef::from_string("1"),
  ));

  // parent last:
  docs.push(parent);
  w.add_documents(&mut random, docs)?;

  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;

  let searcher = new_searcher(&mut random, r.clone())?;

  // never matches:
  let child_query = TermQuery::new(Term::from_text("childBogusField", "bogus"));
  let parents_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("isParent", "yes")));
  CheckJoinIndex::check(r.clone(), &parents_filter)?;
  let child_join_query =
    ToParentBlockJoinQuery::new(child_query, parents_filter.clone(), JoinScoreMode::Avg);

  let weight = searcher.create_weight(
    searcher.rewrite(child_join_query)?,
    *ScoreMode::values().choose(&mut random).unwrap(),
    1.0,
  )?;
  let scorer = weight.scorer(&searcher.get_leaf_contexts()?[0], &searcher)?;
  assert!(scorer.is_none());

  // An absent child term also makes the join return no scorer.
  let child_query = TermQuery::new(Term::from_text("bogus", "bogus"));
  let child_join_query =
    ToParentBlockJoinQuery::new(child_query, parents_filter, JoinScoreMode::Avg);

  let weight = searcher.create_weight(
    searcher.rewrite(child_join_query)?,
    *ScoreMode::values().choose(&mut random).unwrap(),
    1.0,
  )?;
  let scorer = weight.scorer(&searcher.get_leaf_contexts()?[0], &searcher)?;
  assert!(scorer.is_none());

  r.close()?;
  d.close()
}

#[test]
fn test_advance_single_deleted_parent_no_child() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  // The first block has one child and its parent.
  let mut parent_doc = Document::new();
  parent_doc.add(new_string_field(
    &mut random,
    "parent",
    "1",
    Store::No,
    &mut field_types,
  )?);
  parent_doc.add(new_string_field(
    &mut random,
    "isparent",
    "yes",
    Store::No,
    &mut field_types,
  )?);
  let mut child_doc = Document::new();
  child_doc.add(new_string_field(
    &mut random,
    "child",
    "1",
    Store::No,
    &mut field_types,
  )?);
  w.add_documents(&mut random, [child_doc, parent_doc])?;

  let mut parent_doc = Document::new();
  parent_doc.add(new_string_field(
    &mut random,
    "parent",
    "2",
    Store::No,
    &mut field_types,
  )?);
  parent_doc.add(new_string_field(
    &mut random,
    "isparent",
    "yes",
    Store::No,
    &mut field_types,
  )?);
  w.add_documents(&mut random, [parent_doc])?;

  w.delete_documents_with_terms(&mut random, vec![Term::from_text("parent", "2")])?;

  let mut parent_doc = Document::new();
  parent_doc.add(new_string_field(
    &mut random,
    "parent",
    "2",
    Store::No,
    &mut field_types,
  )?);
  parent_doc.add(new_string_field(
    &mut random,
    "isparent",
    "yes",
    Store::No,
    &mut field_types,
  )?);
  let mut child_doc = Document::new();
  child_doc.add(new_string_field(
    &mut random,
    "child",
    "2",
    Store::No,
    &mut field_types,
  )?);
  w.add_documents(&mut random, [child_doc, parent_doc])?;

  let r = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let s = new_searcher(&mut random, r.clone())?;

  // Create a filter that defines "parent" documents in the index - in this case resumes
  let parents_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("isparent", "yes")));
  CheckJoinIndex::check(r.clone(), &parents_filter)?;

  let parent_query = TermQuery::new(Term::from_text("parent", "2"));

  let parent_join_query = ToChildBlockJoinQuery::new(parent_query, parents_filter);
  let topdocs = s.search(parent_join_query, 3)?;
  assert_eq!(1, topdocs.total_hits.value());

  r.close()?;
  dir.close()
}

#[test]
fn test_intersection_with_random_approximation() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let num_blocks = at_least(&mut random, 100);
  for _ in 0..num_blocks {
    let mut docs = Vec::new();
    let num_children = random.random_range(0..3);
    for _ in 0..num_children {
      let mut child = Document::new();
      child.add(StringField::from_string(
        "foo_child",
        if random.random() { "bar" } else { "baz" },
        Store::No,
      )?);
      docs.push(child);
    }
    let mut parent = Document::new();
    parent.add(StringField::from_string("parent", "true", Store::No)?);
    parent.add(StringField::from_string(
      "foo_parent",
      if random.random() { "bar" } else { "baz" },
      Store::No,
    )?);
    docs.push(parent);
    w.add_documents(&mut random, docs)?;
  }
  let reader = w.get_reader(&mut random)?;
  let mut searcher = new_searcher(&mut random, reader)?;
  searcher.set_query_cache(None); // to have real advance() calls

  let parents_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("parent", "true")));
  let to_child = ToChildBlockJoinQuery::new(
    TermQuery::new(Term::from_text("foo_parent", "bar")),
    parents_filter,
  );
  let child_query = TermQuery::new(Term::from_text("foo_child", "baz"));

  let mut bq1 = Builder::new();
  bq1
    .add(to_child.clone(), Occur::Must)?
    .add(child_query.clone(), Occur::Must)?;
  let bq1 = bq1.build();
  let mut bq2 = Builder::new();
  bq2.add(to_child, Occur::Must)?.add(
    RandomApproximationQuery::new(child_query, &mut random),
    Occur::Must,
  )?;
  let bq2 = bq2.build();

  assert_eq!(searcher.count(bq1)?, searcher.count(bq2)?);

  searcher.get_index_reader().close()?;
  w.close(&mut random)?;
  dir.close()
}

// LUCENE-6588
// Delete the first child in each block. The remaining children must still
// receive their parent's score when the live-document mask skips the first child.
#[test]
fn test_parent_scoring_bug() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  let mut docs = vec![
    make_job(&mut random, "java", 2007, &mut field_types)?,
    make_job(&mut random, "python", 2010, &mut field_types)?,
    make_resume(&mut random, "Lisa", "United Kingdom", &mut field_types)?,
  ];
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  docs.push(make_job(&mut random, "java", 2006, &mut field_types)?);
  docs.push(make_job(&mut random, "ruby", 2005, &mut field_types)?);
  docs.push(make_resume(
    &mut random,
    "Frank",
    "United States",
    &mut field_types,
  )?);
  w.add_documents(&mut random, docs)?;
  w.delete_documents_with_terms(&mut random, vec![Term::from_text("skill", "java")])?; // delete the first child of every parent

  let r = w.get_reader(&mut random)?;
  w.close(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r, false)?;

  // Create a filter that defines "parent" documents in the index - in this case resumes
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  let parent_query = PrefixQuery::new(Term::from_text("country", "United"))?;

  let to_child_query = ToChildBlockJoinQuery::new(parent_query, parents_filter);

  let hits = s.search(to_child_query, 10)?;
  assert_eq!(hits.score_docs.len(), 2);
  for (i, hit) in hits.score_docs.iter().enumerate() {
    if hit.score == 0.0 {
      panic!("Failed to calculate score for hit #{i}");
    }
  }

  s.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_to_child_block_join_query_explain() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  let mut docs = vec![
    make_job(&mut random, "java", 2007, &mut field_types)?,
    make_job(&mut random, "python", 2010, &mut field_types)?,
    make_resume(&mut random, "Lisa", "United Kingdom", &mut field_types)?,
  ];
  w.add_documents(&mut random, &mut docs)?;

  docs.clear();
  docs.push(make_job(&mut random, "java", 2006, &mut field_types)?);
  docs.push(make_job(&mut random, "ruby", 2005, &mut field_types)?);
  docs.push(make_resume(
    &mut random,
    "Frank",
    "United States",
    &mut field_types,
  )?);
  w.add_documents(&mut random, docs)?;
  w.delete_documents_with_terms(&mut random, vec![Term::from_text("skill", "java")])?; // delete the first child of every parent

  let r = w.get_reader(&mut random)?;
  w.close(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r, false)?;

  // Create a filter that defines "parent" documents in the index - in this case resumes
  let parents_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  let parent_query = PrefixQuery::new(Term::from_text("country", "United"))?;

  let to_child_query = ToChildBlockJoinQuery::new(parent_query, parents_filter);

  let hits = s.search(to_child_query.clone(), 10)?;
  assert_eq!(hits.score_docs.len(), 2);
  for hit in &hits.score_docs {
    assert_eq!(
      f64::from(hit.score),
      s.explain(to_child_query.clone(), hit.doc)?
        .get_value()
        .to_f64()
        .unwrap()
    );
  }

  s.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_to_child_initial_advance_parent_but_no_kids() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  // degenerate case: first doc has no children
  let first = make_resume(&mut random, "first", "nokids", &mut field_types)?;
  w.add_document(&mut random, first)?;
  let docs = [
    make_job(&mut random, "job", 42, &mut field_types)?,
    make_resume(&mut random, "second", "haskid", &mut field_types)?,
  ];
  w.add_documents(&mut random, docs)?;

  // single segment
  w.force_merge(&mut random, 1)?;

  let r = w.get_reader(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  w.close(&mut random)?;

  let parent_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  let parent_query = TermQuery::new(Term::from_text("docType", "resume"));

  let parent_join_query = ToChildBlockJoinQuery::new(parent_query, parent_filter);

  let weight = s.create_weight(
    s.rewrite(parent_join_query)?,
    *ScoreMode::values().choose(&mut random).unwrap(),
    1.0,
  )?;
  let mut advancing_scorer = weight.scorer(&s.get_leaf_contexts()?[0], &s)?.unwrap();
  let mut next_doc_scorer = weight.scorer(&s.get_leaf_contexts()?[0], &s)?.unwrap();

  let first_kid = next_doc_scorer.next_doc()?;
  assert_ne!(NO_MORE_DOCS, first_kid, "firstKid not found");
  assert_eq!(first_kid, advancing_scorer.advance(0)?);

  s.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_multi_child_queries_of_diff_parent_levels() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  // randomly generate resume->jobs[]->qualifications[]
  let num_resumes = at_least(&mut random, 100);
  for r in 0..num_resumes {
    let mut docs = Vec::new();

    let rv = TestUtil::next_int(&mut random, 1, 10);
    let num_jobs = at_least(&mut random, 10);
    for j in 0..num_jobs {
      let jv = TestUtil::next_int(&mut random, -10, -1); // neg so no overlap with q (both used for "year")

      let num_qualifications = at_least(&mut random, 10);
      for q in 0..num_qualifications {
        docs.push(make_qualification(
          &mut random,
          format!("q{q}_rv{rv}_jv{jv}"),
          q,
          &mut field_types,
        )?);
      }
      docs.push(make_job(
        &mut random,
        format!("j{j}"),
        jv,
        &mut field_types,
      )?);
    }
    docs.push(make_resume(
      &mut random,
      format!("r{r}"),
      format!("rv{rv}"),
      &mut field_types,
    )?);
    w.add_documents(&mut random, docs)?;
  }

  let r = w.get_reader(&mut random)?;
  let s = new_searcher_with_wrap(&mut random, r, false)?;
  w.close(&mut random)?;

  let resume_filter =
    QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "resume")));
  // anything with a skill is a job
  let job_filter = QueryBitSetProducer::new(PrefixQuery::new(Term::from_text("skill", ""))?);

  let num_query_iters = at_least(&mut random, 1);
  for _ in 0..num_query_iters {
    let qjv = TestUtil::next_int(&mut random, -10, -1);
    let qrv = TestUtil::next_int(&mut random, 1, 10);

    let resume_query = ToChildBlockJoinQuery::new(
      TermQuery::new(Term::from_text("country", format!("rv{qrv}"))),
      resume_filter.clone(),
    );

    let job_query = ToChildBlockJoinQuery::new(
      IntPoint::new_range_query("year", qjv, qjv)?,
      job_filter.clone(),
    );

    let mut full_query = Builder::new();
    full_query.add_clause(BooleanClause::new(job_query, Occur::Must))?;
    full_query.add_clause(BooleanClause::new(resume_query, Occur::Must))?;

    let hits = s.search(full_query.build(), 100)?; // NOTE: totally possible that we'll get no matches

    for sd in &hits.score_docs {
      // since we're looking for children of jobs, all results must be qualifications
      let doc = s.get_index_reader().stored_fields()?.document(sd.doc)?;
      let q = doc.get("qualification")?;
      assert!(q.is_some(), "{} has no qualification", sd.doc);
      let q = q.unwrap();
      assert!(q.contains(&format!("jv{qjv}")), "{q} MUST contain jv{qjv}");
      assert!(q.contains(&format!("rv{qrv}")), "{q} MUST contain rv{qrv}");
    }
  }

  s.get_index_reader().close()?;
  dir.close()
}

#[test]
fn test_score_mode() -> Result<()> {
  struct TestSim;

  impl Display for TestSim {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
      f.write_str("TestSim")
    }
  }

  impl Similarity for TestSim {
    type SimScorer = Self;

    fn scorer(
      &self,
      _boost: f32,
      _collection_stats: &CollectionStatistics,
      _term_stats: &[TermStatistics],
    ) -> Result<Self::SimScorer> {
      Ok(Self)
    }
  }

  impl SimScorer for TestSim {
    fn score(&self, freq: f32, _norm: i64) -> f32 {
      freq
    }
  }

  let sim = TestSim;
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();
  let docs: [Vec<Fields>; 4] = [
    vec![new_text_field(&mut random, "foo", "bar bar", Store::No, &mut field_types)?.into()],
    vec![new_text_field(&mut random, "foo", "bar", Store::No, &mut field_types)?.into()],
    vec![],
    vec![
      new_string_field_binary(
        &mut random,
        "type",
        BytesRef::from_string("parent"),
        Store::No,
        &mut field_types,
      )?
      .into(),
    ],
  ];
  w.add_documents_with_similarity(&mut random, docs, &sim)?;
  let reader = w.get_reader(&mut random)?;
  w.close(&mut random)?;
  let searcher = new_searcher_with_similarity(&mut random, reader, Arc::new(sim))?;
  let parents = QueryBitSetProducer::new(TermQuery::new(Term::from_text("type", "parent")));
  for &score_mode in JoinScoreMode::values() {
    let query = ToParentBlockJoinQuery::new(
      TermQuery::new(Term::from_text("foo", "bar")),
      parents.clone(),
      score_mode,
    );
    let top_docs = searcher.search(query, 10)?;
    assert_eq!(1, top_docs.total_hits.value());
    assert_eq!(3, top_docs.score_docs[0].doc);
    let expected_score = match score_mode {
      JoinScoreMode::Avg => 1.5,
      JoinScoreMode::Max => 2.0,
      JoinScoreMode::Min => 1.0,
      JoinScoreMode::None => 0.0,
      JoinScoreMode::Total => 3.0,
    };
    assert_eq!(expected_score, top_docs.score_docs[0].score);
  }
  searcher.get_index_reader().close()?;
  dir.close()
}
