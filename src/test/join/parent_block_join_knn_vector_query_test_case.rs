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
use crate::core::document::fields::Fields;
use crate::core::document::string_field::StringField;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::{IndexReader, IndexReaderContextType};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::query_timeout::{QueryTimeout, QueryTimeoutEnum};
use crate::core::index::standard_directory_reader::StandardDirectoryReader;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::vector_similarity_function::VectorSimilarityFunction;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::Scorer;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::Weight;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::join::{CheckJoinIndex, QueryBitSetProducer};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_merge_policy_with_mock_mp, new_searcher,
  new_string_field, random,
};
use crate::test_framework::f64_equals;
use rand::Rng;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

type Reader = Arc<StandardDirectoryReader<DirEnum>>;
type Searcher = IndexSearcher<IndexReaderContextType<Reader>>;

pub(super) trait ParentBlockJoinKnnVectorQueryTestCase {
  fn encode_ints(i: &[i32]) -> String {
    format!("{i:?}")
  }

  fn parent_filter(reader: &Reader) -> Result<QueryBitSetProducer> {
    // Create a filter that defines "parent" documents in the index
    let parents_filter =
      QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "_parent")));
    CheckJoinIndex::check(reader.clone(), &parents_filter)?;
    Ok(parents_filter)
  }

  fn make_parent<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    children: &[i32],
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
      "id",
      Self::encode_ints(children),
      Store::Yes,
      field_types,
    )?);
    Ok(parent)
  }

  fn get_parent_join_knn_query(
    &self,
    field_name: &str,
    query_vector: Vec<f32>,
    child_filter: Option<Query>,
    k: usize,
    parent_bit_set: Option<QueryBitSetProducer>,
  ) -> Result<Query>;

  fn test_empty_index(&self) -> Result<()> {
    let mut random = random();
    let index_store = self.get_index_store(&mut random, "field", &[])?;
    let reader = Arc::new(directory_reader::open(index_store.clone())?);
    let searcher = new_searcher(&mut random, reader.clone())?;
    let kvq = self.get_parent_join_knn_query(
      "field",
      vec![1.0, 2.0],
      None,
      2,
      Some(QueryBitSetProducer::new(TermQuery::new(Term::from_text(
        "docType", "_parent",
      )))),
    )?;
    self.assert_matches(&searcher, kvq.clone(), 0)?;
    let q = searcher.rewrite(kvq)?;
    assert!(matches!(q, Query::MatchNoDocs(_)));
    reader.close()?;
    index_store.close()
  }

  fn test_index_with_no_vectors_nor_parents(&self) -> Result<()> {
    let mut random = random();
    let d = new_directory_shared(&mut random)?;
    {
      let mut config = new_index_writer_config(&mut random)?;
      config.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
      let w = IndexWriter::new(d.clone(), config)?;
      // Add some documents without a vector
      for _ in 0..5 {
        let mut doc = Document::new();
        doc.add(StringField::from_string("other", "value", Store::No)?);
        w.add_document(doc)?;
      }
      w.close()?;
    }
    let reader = Arc::new(directory_reader::open(d.clone())?);
    let searcher = IndexSearcher::new(reader.clone().get_context()?)?;
    // Create parent filter directly, tests use "check" to verify parentIds exist. Production
    // may not
    // verify we handle it gracefully
    let parent_filter =
      QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "_parent")));
    let query = self.get_parent_join_knn_query(
      "field",
      vec![2.0, 2.0],
      None,
      3,
      Some(parent_filter.clone()),
    )?;
    let top_docs = searcher.search(query, 3)?;
    assert_eq!(0, top_docs.total_hits.value());
    assert_eq!(0, top_docs.score_docs.len());

    // Test with match_all filter and large k to test exact search
    let query = self.get_parent_join_knn_query(
      "field",
      vec![2.0, 2.0],
      Some(MatchAllDocsQuery::new().into()),
      10,
      Some(parent_filter),
    )?;
    let top_docs = searcher.search(query, 3)?;
    assert_eq!(0, top_docs.total_hits.value());
    assert_eq!(0, top_docs.score_docs.len());
    reader.close()?;
    d.close()
  }

  fn test_index_with_no_parents(&self) -> Result<()> {
    let mut random = random();
    let d = new_directory_shared(&mut random)?;
    {
      let mut config = new_index_writer_config(&mut random)?;
      config.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
      let w = IndexWriter::new(d.clone(), config)?;
      let mut field_types = HashMap::new();
      for i in 0..3 {
        let mut doc = Document::new();
        doc.add(self.get_knn_vector_field("field", vec![2.0, 2.0])?);
        doc.add(new_string_field(
          &mut random,
          "id",
          i.to_string(),
          Store::Yes,
          &mut field_types,
        )?);
        w.add_document(doc)?;
      }
      // Add some documents without a vector
      for _ in 0..5 {
        let mut doc = Document::new();
        doc.add(StringField::from_string("other", "value", Store::No)?);
        w.add_document(doc)?;
      }
      w.close()?;
    }
    let reader = Arc::new(directory_reader::open(d.clone())?);
    let searcher = IndexSearcher::new(reader.clone().get_context()?)?;
    // Create parent filter directly, tests use "check" to verify parentIds exist. Production
    // may not
    // verify we handle it gracefully
    let parent_filter =
      QueryBitSetProducer::new(TermQuery::new(Term::from_text("docType", "_parent")));
    let query = self.get_parent_join_knn_query(
      "field",
      vec![2.0, 2.0],
      None,
      3,
      Some(parent_filter.clone()),
    )?;
    let top_docs = searcher.search(query, 3)?;
    assert_eq!(0, top_docs.total_hits.value());
    assert_eq!(0, top_docs.score_docs.len());

    // Test with match_all filter and large k to test exact search
    let query = self.get_parent_join_knn_query(
      "field",
      vec![2.0, 2.0],
      Some(MatchAllDocsQuery::new().into()),
      10,
      Some(parent_filter),
    )?;
    let top_docs = searcher.search(query, 3)?;
    assert_eq!(0, top_docs.total_hits.value());
    assert_eq!(0, top_docs.score_docs.len());
    reader.close()?;
    d.close()
  }

  fn test_filter_with_no_vector_matches(&self) -> Result<()> {
    let mut random = random();
    let index_store = self.get_index_store(
      &mut random,
      "field",
      &[vec![0.0, 1.0], vec![1.0, 2.0], vec![0.0, 0.0]],
    )?;
    let reader = Arc::new(directory_reader::open(index_store.clone())?);
    let searcher = new_searcher(&mut random, reader.clone())?;
    let filter = TermQuery::new(Term::from_text("other", "value"));
    let parent_filter = Self::parent_filter(&reader)?;
    let kvq = self.get_parent_join_knn_query(
      "field",
      vec![1.0, 2.0],
      Some(filter.into()),
      2,
      Some(parent_filter),
    )?;
    let top_docs = searcher.search(kvq, 3)?;
    assert_eq!(0, top_docs.total_hits.value());
    reader.close()?;
    index_store.close()
  }

  fn test_scoring_with_multiple_children(&self) -> Result<()> {
    let mut random = random();
    let d = new_directory_shared(&mut random)?;
    {
      let mut config = new_index_writer_config(&mut random)?;
      config.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
      let w = IndexWriter::new(d.clone(), config)?;
      let mut field_types = HashMap::new();
      let mut to_add = Vec::new();
      for j in 1..=5 {
        let mut doc = Document::new();
        doc.add(self.get_knn_vector_field("field", vec![j as f32, j as f32])?);
        doc.add(new_string_field(
          &mut random,
          "id",
          j.to_string(),
          Store::Yes,
          &mut field_types,
        )?);
        to_add.push(doc);
      }
      to_add.push(self.make_parent(&mut random, &[1, 2, 3, 4, 5], &mut field_types)?);
      w.add_documents(to_add)?;

      let mut to_add = Vec::new();
      for j in 7..=11 {
        let mut doc = Document::new();
        doc.add(self.get_knn_vector_field("field", vec![j as f32, j as f32])?);
        doc.add(new_string_field(
          &mut random,
          "id",
          j.to_string(),
          Store::Yes,
          &mut field_types,
        )?);
        to_add.push(doc);
      }
      to_add.push(self.make_parent(&mut random, &[6, 7, 8, 9, 10], &mut field_types)?);
      w.add_documents(to_add)?;
      w.force_merge(1)?;
      w.close()?;
    }
    let reader = Arc::new(directory_reader::open(d.clone())?);
    assert_eq!(1, reader.clone().get_context()?.leaves()?.len());
    let searcher = IndexSearcher::new(reader.clone().get_context()?)?;
    let parent_filter = Self::parent_filter(searcher.get_index_reader())?;
    let query = self.get_parent_join_knn_query(
      "field",
      vec![2.0, 2.0],
      None,
      3,
      Some(parent_filter.clone()),
    )?;
    self.assert_scorer_results(&searcher, query, &[1.0, 1.0 / 51.0], &["2", "7"], 2)?;

    let query = self.get_parent_join_knn_query(
      "field",
      vec![6.0, 6.0],
      None,
      3,
      Some(parent_filter.clone()),
    )?;
    self.assert_scorer_results(&searcher, query, &[1.0 / 3.0, 1.0 / 3.0], &["5", "7"], 2)?;
    let query = self.get_parent_join_knn_query(
      "field",
      vec![6.0, 6.0],
      Some(MatchAllDocsQuery::new().into()),
      20,
      Some(parent_filter.clone()),
    )?;
    self.assert_scorer_results(&searcher, query, &[1.0 / 3.0, 1.0 / 3.0], &["5", "7"], 2)?;

    let query = self.get_parent_join_knn_query(
      "field",
      vec![6.0, 6.0],
      Some(MatchAllDocsQuery::new().into()),
      1,
      Some(parent_filter),
    )?;
    self.assert_scorer_results(&searcher, query, &[1.0 / 3.0, 1.0 / 3.0], &["5", "7"], 1)?;
    reader.close()?;
    d.close()
  }

  /// Test that when vectors are abnormally distributed among segments, we still find the top K.
  fn test_skewed_index(&self) -> Result<()> {
    // We have to choose the numbers carefully here so that some segment has more than the expected
    // number of top K documents, but no more than K documents in total (otherwise we might occasionally
    // randomly fail to find one).
    let mut random = random();
    let d = new_directory_shared(&mut random)?;
    {
      let w = IndexWriter::new(d.clone(), IndexWriterConfig::new()?)?;
      let mut field_types = HashMap::new();
      let mut r = 0;
      for _ in 0..5 {
        for _ in 0..5 {
          let mut to_add = Vec::new();
          let mut doc = Document::new();
          doc.add(self.get_knn_vector_field("field", vec![r as f32, r as f32])?);
          doc.add(new_string_field(
            &mut random,
            "id",
            r.to_string(),
            Store::Yes,
            &mut field_types,
          )?);
          to_add.push(doc);
          to_add.push(self.make_parent(&mut random, &[r], &mut field_types)?);
          w.add_documents(to_add)?;
          r += 1;
        }
        w.flush()?;
      }
      w.close()?;
    }
    let reader = Arc::new(directory_reader::open(d.clone())?);
    let searcher = new_searcher(&mut random, reader.clone())?;
    let results = searcher.search(
      self.get_parent_join_knn_query(
        "field",
        vec![0.0, 0.0],
        None,
        8,
        Some(Self::parent_filter(searcher.get_index_reader())?),
      )?,
      10,
    )?;
    assert_eq!(8, results.score_docs.len());
    self.assert_id_matches(&reader, "0", results.score_docs[0].doc)?;
    self.assert_id_matches(&reader, "7", results.score_docs[7].doc)?;

    // test some results in the middle of the sequence - also tests docid tiebreaking
    let results = searcher.search(
      self.get_parent_join_knn_query(
        "field",
        vec![10.0, 10.0],
        None,
        8,
        Some(Self::parent_filter(searcher.get_index_reader())?),
      )?,
      10,
    )?;
    assert_eq!(8, results.score_docs.len());
    self.assert_id_matches(&reader, "10", results.score_docs[0].doc)?;
    self.assert_id_matches(&reader, "6", results.score_docs[7].doc)?;
    reader.close()?;
    d.close()
  }

  /// Test that the query times out correctly.
  fn test_timeout(&self) -> Result<()> {
    let mut random = random();
    let index_store = self.get_index_store(
      &mut random,
      "field",
      &[vec![0.0, 1.0], vec![1.0, 2.0], vec![0.0, 0.0]],
    )?;
    let reader = Arc::new(directory_reader::open(index_store.clone())?);
    let parent_filter = Self::parent_filter(&reader)?;
    let mut searcher = new_searcher(&mut random, reader.clone())?;

    let query = self.get_parent_join_knn_query(
      "field",
      vec![1.0, 2.0],
      None,
      2,
      Some(parent_filter.clone()),
    )?;
    let exact_query = self.get_parent_join_knn_query(
      "field",
      vec![1.0, 2.0],
      Some(MatchAllDocsQuery::new().into()),
      10,
      Some(parent_filter),
    )?;

    assert_eq!(2, searcher.count(query.clone())?); // Expect some results without timeout
    assert_eq!(3, searcher.count(exact_query.clone())?); // Same for exact search

    searcher.set_timeout(QueryTimeoutEnum::custom(AlwaysTimeout)); // Immediately timeout
    assert_eq!(0, searcher.count(query.clone())?); // Expect no results with the timeout
    assert_eq!(0, searcher.count(exact_query.clone())?); // Same for exact search

    searcher.set_timeout(QueryTimeoutEnum::custom(CountingQueryTimeout::new(1))); // Only score 1 parent
    // Note: We get partial results when the HNSW graph has 1 layer, but no results for > 1 layer
    // because the timeout is exhausted while finding the best entry node for the last level
    assert!(searcher.count(query)? <= 1); // Expect at most 1 result

    searcher.set_timeout(QueryTimeoutEnum::custom(CountingQueryTimeout::new(1))); // Only score 1 parent
    assert_eq!(1, searcher.count(exact_query)?); // Expect only 1 result
    reader.close()?;
    index_store.close()
  }

  fn get_index_store<R: Rng + ?Sized>(
    &self,
    random: &mut R,
    field: &str,
    contents: &[Vec<f32>],
  ) -> Result<Arc<DirEnum>> {
    let index_store = new_directory_shared(random)?;
    let mut config = new_index_writer_config(random)?;
    config.set_merge_policy(new_merge_policy_with_mock_mp(random, false)?);
    let writer = RandomIndexWriter::with_config(random, index_store.clone(), config);
    let mut field_types = HashMap::new();
    for (i, content) in contents.iter().enumerate() {
      let mut to_add = Vec::new();
      let mut doc = Document::new();
      doc.add(self.get_knn_vector_field(field, content.clone())?);
      doc.add(new_string_field(
        random,
        "id",
        i.to_string(),
        Store::Yes,
        &mut field_types,
      )?);
      to_add.push(doc);
      to_add.push(self.make_parent(random, &[i as i32], &mut field_types)?);
      writer.add_documents(random, to_add)?;
    }
    // Add some documents without a vector
    for _ in 0..5 {
      let mut to_add = Vec::new();
      let mut doc = Document::new();
      doc.add(StringField::from_string("other", "value", Store::No)?);
      to_add.push(doc);
      to_add.push(self.make_parent(random, &[], &mut field_types)?);
      writer.add_documents(random, to_add)?;
    }
    writer.close(random)?;
    Ok(index_store)
  }

  fn get_knn_vector_field(&self, name: &str, vector: Vec<f32>) -> Result<Fields>;

  fn get_knn_vector_field_with_similarity(
    &self,
    name: &str,
    vector: Vec<f32>,
    vector_similarity_function: VectorSimilarityFunction,
  ) -> Result<Fields>;

  fn assert_matches(&self, searcher: &Searcher, q: Query, expected_matches: usize) -> Result<()> {
    let result = searcher.search(q, 1000)?.score_docs;
    assert_eq!(expected_matches, result.len());
    Ok(())
  }

  fn assert_id_matches(&self, reader: &Reader, expected_id: &str, doc_id: i32) -> Result<()> {
    let doc = reader.stored_fields()?.document(doc_id)?;
    let actual_id = doc.get("id")?;
    assert_eq!(Some(expected_id), actual_id.as_deref());
    Ok(())
  }

  fn assert_scorer_results(
    &self,
    searcher: &Searcher,
    query: Query,
    possible_scores: &[f32],
    possible_ids: &[&str],
    count: usize,
  ) -> Result<()> {
    let reader = searcher.get_index_reader();
    let rewritten = query.rewrite(searcher)?.unwrap_or(query);
    let weight = searcher.create_weight(rewritten, ScoreMode::Complete, 1.0)?;
    let mut scorer = weight
      .scorer(&searcher.get_leaf_contexts()?[0], searcher)?
      .unwrap();
    // prior to advancing, score is undefined
    assert_eq!(-1, scorer.scoring_doc_id()?);
    assert!(matches!(
      scorer.score().as_ref().map_err(LuceneError::kind),
      Err(LuceneErrorKind::ArrayIndexOutOfBounds(_))
    ));
    let id_to_score: HashMap<&str, f32> = (0..possible_ids.len())
      .map(|i| (possible_ids[i], possible_scores[i]))
      .collect();
    for _ in 0..count {
      let doc_id = scorer.next_doc()?;
      assert_ne!(NO_MORE_DOCS, doc_id);
      let doc = reader.stored_fields()?.document(doc_id)?;
      let actual_id = doc.get("id")?.unwrap();
      assert!(id_to_score.contains_key(actual_id.as_ref()));
      assert!(f64_equals(
        f64::from(id_to_score[actual_id.as_ref()]),
        f64::from(scorer.score()?),
        0.0001,
      ));
    }
    Ok(())
  }
}

struct AlwaysTimeout;

impl QueryTimeout for AlwaysTimeout {
  fn should_exit(&self) -> bool {
    true
  }
}

struct CountingQueryTimeout {
  remaining: AtomicUsize,
}

impl CountingQueryTimeout {
  fn new(count: usize) -> Self {
    Self {
      remaining: AtomicUsize::new(count),
    }
  }
}

impl QueryTimeout for CountingQueryTimeout {
  fn should_exit(&self) -> bool {
    self
      .remaining
      .try_update(Ordering::SeqCst, Ordering::SeqCst, |remaining| {
        remaining.checked_sub(1)
      })
      .is_err()
  }
}
