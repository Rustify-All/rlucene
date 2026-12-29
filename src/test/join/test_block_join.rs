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
use crate::core::document::int_point::IntPoint;
use crate::core::document::knn_float_vector_field::KnnFloatVectorField;
use crate::core::document::stored_field::StoredField;
use crate::core::document::string_field::StringField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::{BooleanClause, Occur};
use crate::core::search::boolean_query::Builder;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::index_searcher::DefaultIndexSearcher;
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::query::Query;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocs;
use crate::core::search::top_field_docs::TopFieldDocs;
use crate::core::search::total_hits::{Relation, TotalHits};
use crate::core::search::weight::Weight;
use crate::core::store::directory::DirEnum;
use crate::core::util::bit_set::BitSet;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::join::{BitSetProducer, CheckJoinIndex, QueryBitSetProducer, ToChildBlockJoinQuery};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::random_approximation_query::RandomApproximationQuery;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_index_writer_config, new_merge_policy_with_mock_mp,
  new_searcher, new_searcher_with_wrap, new_string_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::prelude::IndexedRandom;
use rand::{Rng, RngExt};
use std::collections::{BTreeMap, HashMap};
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

#[allow(dead_code)]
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

#[allow(dead_code)]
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
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_empty_child_filter() {}

#[test]
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_bq_should_joined_child() {}

#[test]
#[ignore = "requires DiversifyingChildrenFloatKnnVectorQuery"]
fn test_simple_knn() {}

#[test]
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_simple() {}

#[allow(dead_code)]
fn skill(skill: &str) -> Query {
  TermQuery::new(Term::from_text("skill", skill)).into()
}

#[test]
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_simple_filter() {}

#[allow(dead_code)]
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

#[allow(dead_code)]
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
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_boost_bug() {}

#[allow(dead_code)]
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

#[allow(dead_code)]
fn random_parent_term<R: Rng + ?Sized>(random: &mut R, values: &[String]) -> Term {
  Term::from_text("parent0", &values[random.random_range(0..values.len())])
}

#[allow(dead_code)]
fn random_child_term<R: Rng + ?Sized>(random: &mut R, values: &[String]) -> Term {
  Term::from_text("child0", &values[random.random_range(0..values.len())])
}

#[allow(dead_code)]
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
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_random() {}

#[allow(dead_code)]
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

#[allow(dead_code)]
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
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_multi_child_types() {}

#[test]
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_advance_single_parent_single_child() {}

#[test]
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_advance_single_parent_no_child() {}

#[test]
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_child_query_never_matches() {}

#[test]
fn test_advance_single_deleted_parent_no_child() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let mut field_types = HashMap::new();

  // First doc with 1 children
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
// delete documents to simulate FilteredQuery applying a filter as acceptDocs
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
#[ignore = "requires ToParentBlockJoinQuery"]
fn test_score_mode() {}
