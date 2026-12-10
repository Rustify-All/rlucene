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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::MAX_TERM_LENGTH;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::boolean_clause::{BooleanClause, Occur};
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::query::Query;
use crate::core::search::similarities_impl::bm25_similarity::BM25Similarity;
use crate::core::search::term_query::TermQuery;
use crate::core::store::directory::DirEnum;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use crate::core::util::priority_queue::{Compare, PriorityQueue};
use crate::queries::common_terms_query::CommonTermsQuery;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::DefaultCRReaderShared;
use crate::test_framework::core::util::line_file_docs::LineFileDocs;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, get_only_leaf_reader, new_directory_shared, new_index_writer_config_with_analyzer,
  new_merge_policy_with_mock_mp, new_searcher, new_string_field, new_text_field, random,
  random_from_seed,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::{Rng, RngExt};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

#[test]
fn test_basics() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let analyzer = Arc::new(MockAnalyzer::new(&mut random));
  let writer = RandomIndexWriter::with_analyzer(
    &mut random,
    dir.clone(),
    Box::new(analyzer.clone()) as Box<dyn Analyzer>,
  )?;
  let docs = [
    "this is the end of the world right",
    "is this it or maybe not",
    "this is the end of the universe as we know it",
    "there is the famous restaurant at the end of the universe",
  ];
  let mut field_to_type = HashMap::new();
  for (i, text) in docs.into_iter().enumerate() {
    let mut doc = Document::new();
    doc.add(new_string_field(
      &mut random,
      "id",
      i.to_string(),
      Store::Yes,
      &mut field_to_type,
    )?);
    doc.add(new_text_field(
      &mut random,
      "field",
      text,
      Store::No,
      &mut field_to_type,
    )?);
    writer.add_document(&mut random, doc)?;
  }

  let reader = Arc::new(writer.get_reader(&mut random)?);
  let searcher = new_searcher(&mut random, reader.clone())?;
  let id = |doc_id| -> Result<Option<String>> {
    Ok(
      reader
        .stored_fields()?
        .document(doc_id)?
        .get("id")?
        .map(Cow::into_owned),
    )
  };
  {
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world", "universe", "right"] {
      query.add(Term::from_text("field", term));
    }
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 3);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
    assert_eq!(Some("2"), id(search.score_docs[1].doc)?.as_deref());
    assert_eq!(Some("3"), id(search.score_docs[2].doc)?.as_deref());
  }

  {
    // Only high-frequency terms.
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end"] {
      query.add(Term::from_text("field", term));
    }
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 2);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
    assert_eq!(Some("2"), id(search.score_docs[1].doc)?.as_deref());
  }

  {
    // Low-frequency terms are mandatory.
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Must,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world"] {
      query.add(Term::from_text("field", term));
    }
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 1);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
  }

  {
    // Low-frequency terms are mandatory.
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Must,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    query.add(Term::from_text("field", "restaurant"));
    query.add(Term::from_text("field", "universe"));
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 1);
    assert_eq!(Some("3"), id(search.score_docs[0].doc)?.as_deref());
  }
  drop(searcher);
  close_index(reader, writer, dir, analyzer, &mut random)
}

#[test]
fn test_equals_hash_code() -> Result<()> {
  let mut random = random();
  let mut query = CommonTermsQuery::new(
    random_occur(&mut random),
    random_occur(&mut random),
    random.random(),
  )?;
  let terms = at_least(&mut random, 2);
  for _ in 0..terms {
    query.add(Term::from_text(
      TestUtil::random_realistic_unicode_string(&mut random),
      TestUtil::random_realistic_unicode_string(&mut random),
    ));
  }
  let base_query: Query = query.clone().into();
  QueryUtils::check_from_query(&base_query);
  // Java's checkHashEquals also checks equality against an unrelated query class.
  QueryUtils::check_unequal(&base_query, &MatchNoDocsQuery::new().into());
  QueryUtils::check_unequal(
    &CommonTermsQuery::new(
      random_occur(&mut random),
      random_occur(&mut random),
      random.random(),
    )?,
    &query,
  );

  {
    let seed = random.random();
    let mut r = random_from_seed(seed);
    let mut left = CommonTermsQuery::new(random_occur(&mut r), random_occur(&mut r), r.random())?;
    let left_terms = at_least(&mut r, 2);
    for _ in 0..left_terms {
      left.add(Term::from_text(
        TestUtil::random_realistic_unicode_string(&mut r),
        TestUtil::random_realistic_unicode_string(&mut r),
      ));
    }
    left.set_high_freq_minimum_number_should_match(r.random_range(0..4) as f32);
    left.set_low_freq_minimum_number_should_match(r.random_range(0..4) as f32);

    let mut r = random_from_seed(seed);
    let mut right = CommonTermsQuery::new(random_occur(&mut r), random_occur(&mut r), r.random())?;
    let right_terms = at_least(&mut r, 2);
    for _ in 0..right_terms {
      right.add(Term::from_text(
        TestUtil::random_realistic_unicode_string(&mut r),
        TestUtil::random_realistic_unicode_string(&mut r),
      ));
    }
    right.set_high_freq_minimum_number_should_match(r.random_range(0..4) as f32);
    right.set_low_freq_minimum_number_should_match(r.random_range(0..4) as f32);
    QueryUtils::check_equal(&left, &right);
  }
  Ok(())
}

fn random_occur<R: Rng + ?Sized>(random: &mut R) -> Occur {
  if random.random() {
    Occur::Must
  } else {
    Occur::Should
  }
}

// Java rejects a null term. Rust's Term parameter is non-nullable.
#[test]
fn test_null_term() {}

#[test]
fn test_min_should_match() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let analyzer = Arc::new(MockAnalyzer::new(&mut random));
  let mut config = new_index_writer_config_with_analyzer(
    &mut random,
    Box::new(analyzer.clone()) as Box<dyn Analyzer>,
  )?;
  config.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
  let docs = [
    "this is the end of the world right",
    "is this it or maybe not",
    "this is the end of the universe as we know it",
    "there is the famous restaurant at the end of the universe",
  ];
  let mut field_to_type = HashMap::new();
  for (i, text) in docs.into_iter().enumerate() {
    let mut doc = Document::new();
    doc.add(new_string_field(
      &mut random,
      "id",
      i.to_string(),
      Store::Yes,
      &mut field_to_type,
    )?);
    doc.add(new_text_field(
      &mut random,
      "field",
      text,
      Store::No,
      &mut field_to_type,
    )?);
    writer.add_document(&mut random, doc)?;
  }

  let reader = Arc::new(writer.get_reader(&mut random)?);
  let searcher = new_searcher(&mut random, reader.clone())?;
  let id = |doc_id| -> Result<Option<String>> {
    Ok(
      reader
        .stored_fields()?
        .document(doc_id)?
        .get("id")?
        .map(Cow::into_owned),
    )
  };
  {
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world", "universe", "right"] {
      query.add(Term::from_text("field", term));
    }
    query.set_low_freq_minimum_number_should_match(0.5);
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 1);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
  }
  {
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world", "universe", "right"] {
      query.add(Term::from_text("field", term));
    }
    query.set_low_freq_minimum_number_should_match(2.0);
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 1);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
  }

  {
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world", "universe", "right"] {
      query.add(Term::from_text("field", term));
    }
    query.set_low_freq_minimum_number_should_match(0.49);
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 3);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
    assert_eq!(Some("2"), id(search.score_docs[1].doc)?.as_deref());
    assert_eq!(Some("3"), id(search.score_docs[2].doc)?.as_deref());
  }

  {
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world", "universe", "right"] {
      query.add(Term::from_text("field", term));
    }
    query.set_low_freq_minimum_number_should_match(1.0);
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 3);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
    assert_eq!(Some("2"), id(search.score_docs[1].doc)?.as_deref());
    assert_eq!(Some("3"), id(search.score_docs[2].doc)?.as_deref());
    assert!(search.score_docs[1].score >= search.score_docs[2].score);
  }

  {
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world", "universe", "right"] {
      query.add(Term::from_text("field", term));
    }
    query.set_low_freq_minimum_number_should_match(1.0);
    query.set_high_freq_minimum_number_should_match(4.0);
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 3);
    assert_eq!(search.score_docs[1].score, search.score_docs[2].score);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
    // Documents 2 and 3 only score on the low-frequency terms.
    assert_eq!(
      HashSet::from([Some("2".to_string()), Some("3".to_string())]),
      HashSet::from([id(search.score_docs[1].doc)?, id(search.score_docs[2].doc)?])
    );
  }

  {
    // All terms are high-frequency, so the optional clauses use the high-frequency minimum.
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "the"] {
      query.add(Term::from_text("field", term));
    }
    query.set_low_freq_minimum_number_should_match(1.0);
    query.set_high_freq_minimum_number_should_match(2.0);
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 4);
  }

  {
    // All terms are high-frequency and required, so each of them must match.
    let mut query = CommonTermsQuery::new(
      Occur::Must,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "the"] {
      query.add(Term::from_text("field", term));
    }
    query.set_low_freq_minimum_number_should_match(1.0);
    query.set_high_freq_minimum_number_should_match(2.0);
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 2);
    assert_eq!(
      HashSet::from([Some("0".to_string()), Some("2".to_string())]),
      HashSet::from([id(search.score_docs[0].doc)?, id(search.score_docs[1].doc)?])
    );
  }
  drop(searcher);
  close_index(reader, writer, dir, analyzer, &mut random)
}

/// `MUST_NOT` is unsupported.
#[test]
fn test_illegal_occur() {
  let mut random = random();
  let err = CommonTermsQuery::new(Occur::MustNot, random_occur(&mut random), random.random())
    .expect_err("a high-frequency MUST_NOT clause must be rejected");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));

  let err = CommonTermsQuery::new(random_occur(&mut random), Occur::MustNot, random.random())
    .expect_err("a low-frequency MUST_NOT clause must be rejected");
  assert!(matches!(err.kind(), LuceneErrorKind::IllegalArgument(_)));
}

#[test]
fn test_extend() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let analyzer = Arc::new(MockAnalyzer::new(&mut random));
  let writer = RandomIndexWriter::with_analyzer(
    &mut random,
    dir.clone(),
    Box::new(analyzer.clone()) as Box<dyn Analyzer>,
  )?;
  let docs = [
    "this is the end of the world right",
    "is this it or maybe not",
    "this is the end of the universe as we know it",
    "there is the famous restaurant at the end of the universe",
  ];
  let mut field_to_type = HashMap::new();
  for (i, text) in docs.into_iter().enumerate() {
    let mut doc = Document::new();
    doc.add(new_string_field(
      &mut random,
      "id",
      i.to_string(),
      Store::Yes,
      &mut field_to_type,
    )?);
    doc.add(new_text_field(
      &mut random,
      "field",
      text,
      Store::No,
      &mut field_to_type,
    )?);
    writer.add_document(&mut random, doc)?;
  }

  let reader = Arc::new(writer.get_reader(&mut random)?);
  let mut searcher = new_searcher(&mut random, reader.clone())?;
  // Disable randomized similarity. DFI can score stop words as zero, making a boost ineffective.
  searcher.set_similarity(BM25Similarity::new()?);
  let id = |doc_id| -> Result<Option<String>> {
    Ok(
      reader
        .stored_fields()?
        .document(doc_id)?
        .get("id")?
        .map(Cow::into_owned),
    )
  };
  {
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world", "universe", "right"] {
      query.add(Term::from_text("field", term));
    }
    let search = searcher.search(query, 10)?;
    assert_eq!(search.total_hits.value(), 3);
    assert_eq!(Some("0"), id(search.score_docs[0].doc)?.as_deref());
    assert_eq!(Some("2"), id(search.score_docs[1].doc)?.as_deref());
    assert_eq!(Some("3"), id(search.score_docs[2].doc)?.as_deref());
  }

  {
    // The extended query boosts the term query for field:universe by 100x.
    let mut query = CommonTermsQuery::new(
      Occur::Should,
      Occur::Should,
      if random.random() { 2.0 } else { 0.5 },
    )?;
    for term in ["is", "this", "end", "world", "universe", "right"] {
      query.add(Term::from_text("field", term));
    }
    let rewritten = query.rewrite_query(&searcher, boost_universe)?;
    let search = searcher.search(rewritten, 10)?;
    assert_eq!(search.total_hits.value(), 3);
    assert_eq!(Some("2"), id(search.score_docs[0].doc)?.as_deref());
    assert_eq!(Some("3"), id(search.score_docs[1].doc)?.as_deref());
    assert_eq!(Some("0"), id(search.score_docs[2].doc)?.as_deref());
  }
  drop(searcher);
  close_index(reader, writer, dir, analyzer, &mut random)
}

#[test]
fn test_random_index() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut analyzer = MockAnalyzer::new(&mut random);
  analyzer.set_max_token_length(TestUtil::next_int(&mut random, 1, MAX_TERM_LENGTH));
  let analyzer = Arc::new(analyzer);
  let writer = RandomIndexWriter::with_analyzer(
    &mut random,
    dir.clone(),
    Box::new(analyzer.clone()) as Box<dyn Analyzer>,
  )?;
  create_random_index(
    at_least(&mut random, 50),
    &writer,
    random.random(),
    &mut random,
  )?;
  writer.force_merge(&mut random, 1)?;
  let reader = Arc::new(writer.get_reader(&mut random)?);
  let result = {
    let wrapper = get_only_leaf_reader(reader.clone())?;
    let field = "body";
    let terms = wrapper.terms(field)?.expect("body terms should exist");
    let mut low_freq_queue = PriorityQueue::new(5, TermFreqOrder::<true>)?;
    let mut high_freq_queue = PriorityQueue::new(5, TermFreqOrder::<false>)?;
    catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      let mut iterator = terms.iterator()?;
      while iterator.next()?.is_some() {
        if high_freq_queue.size() < 5 {
          high_freq_queue.add(TermAndFreq::new(
            iterator.term()?.into_owned(),
            iterator.doc_freq()?,
          ))?;
          low_freq_queue.add(TermAndFreq::new(
            iterator.term()?.into_owned(),
            iterator.doc_freq()?,
          ))?;
        } else {
          if high_freq_queue.top().expect("queue should be full").freq < iterator.doc_freq()? {
            let top = high_freq_queue.top_mut().expect("queue should be full");
            top.freq = iterator.doc_freq()?;
            top.term = iterator.term()?.into_owned();
            high_freq_queue.update_top()?;
          }

          if low_freq_queue.top().expect("queue should be full").freq > iterator.doc_freq()? {
            let top = low_freq_queue.top_mut().expect("queue should be full");
            top.freq = iterator.doc_freq()?;
            top.term = iterator.term()?.into_owned();
            low_freq_queue.update_top()?;
          }
        }
      }
      let low_freq = low_freq_queue
        .top()
        .expect("expected low-frequency terms")
        .freq;
      let high_freq = high_freq_queue
        .top()
        .expect("expected high-frequency terms")
        .freq;
      // As in Java's "unlucky index" assumption, skip coinciding frequency ranges.
      if high_freq - 1 <= low_freq {
        return Ok(());
      }
      let high_terms = queue_to_list(&mut high_freq_queue)?;
      let low_terms = queue_to_list(&mut low_freq_queue)?;

      let searcher = new_searcher(&mut random, reader.clone())?;
      let low_freq_occur = random_occur(&mut random);
      let mut verify_query = Builder::new();
      let mut cq = CommonTermsQuery::new(
        random_occur(&mut random),
        low_freq_occur,
        (high_freq - 1) as f32,
      )?;
      for term_and_freq in low_terms {
        cq.add(Term::new(field, term_and_freq.term.clone()));
        verify_query.add_clause(BooleanClause::new(
          TermQuery::new(Term::new(field, term_and_freq.term)),
          low_freq_occur,
        ))?;
      }
      for term_and_freq in high_terms {
        cq.add(Term::new(field, term_and_freq.term));
      }

      let cq_search = searcher.search(cq.clone(), reader.max_doc()? as usize)?;

      let verify_search = searcher.search(verify_query.build(), reader.max_doc()? as usize)?;
      assert_eq!(
        verify_search.total_hits.value(),
        cq_search.total_hits.value()
      );
      let mut hits = HashSet::new();
      for doc in verify_search.score_docs {
        hits.insert(doc.doc);
      }

      for doc in cq_search.score_docs {
        assert!(hits.remove(&doc.doc));
      }

      assert!(hits.is_empty());

      // Force a single segment before QueryUtils checks the leaf reader. With multiple
      // segments, each leaf can have different statistics from the top-level reader,
      // which can change the rewritten query or its results.
      writer.force_merge(&mut random, 1)?;
      let reader2 = Arc::new(writer.get_reader(&mut random)?);
      let searcher2 = new_searcher(&mut random, reader2.clone())?;
      QueryUtils::check_from_searcher(&mut random, cq, &searcher2)?;
      drop(searcher2);
      reader2.close()
    }))
  };
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    close_index(reader, writer, dir, analyzer, &mut random)
  }));
  IOUtils::finally_caught_result(result, close_result)
}

fn queue_to_list<C: Compare<TermAndFreq>>(
  queue: &mut PriorityQueue<TermAndFreq, C>,
) -> Result<Vec<TermAndFreq>> {
  let mut terms = Vec::new();
  while let Some(term) = queue.pop()? {
    terms.push(term);
  }
  Ok(terms)
}

struct TermAndFreq {
  term: BytesRef<Vec<u8>>,
  freq: i32,
}

impl TermAndFreq {
  fn new(term: BytesRef<Vec<u8>>, freq: i32) -> Self {
    Self { term, freq }
  }
}

struct TermFreqOrder<const LOW_FREQ: bool>;

impl<const LOW_FREQ: bool> Compare<TermAndFreq> for TermFreqOrder<LOW_FREQ> {
  fn less_than(&self, a: &TermAndFreq, b: &TermAndFreq) -> Result<bool> {
    Ok(if LOW_FREQ {
      a.freq > b.freq
    } else {
      a.freq < b.freq
    })
  }
}

/// Populates the writer with random documents reproducible from the supplied seed.
pub fn create_random_index<R: Rng + ?Sized>(
  num_docs: i32,
  writer: &RandomIndexWriter<DirEnum>,
  seed: u64,
  writer_random: &mut R,
) -> Result<()> {
  let mut document_random = random_from_seed(seed);
  // LineFileDocs provides realistic source text.
  let mut line_file_docs = LineFileDocs::new(&mut document_random)?;

  // TODO: Add fields with documents and frequencies but no positions. LineFileDocs
  // does not cover every combination.
  for _ in 0..num_docs {
    writer.add_document(writer_random, line_file_docs.next_doc()?)?;
  }

  line_file_docs.close();
  Ok(())
}

// Replaces Java's test-only newTermQuery override after the term states are attached.
fn boost_universe(query: TermQuery) -> Result<Query> {
  if query.get_term().text()? == "universe" {
    return Ok(BoostQuery::new(query, 100.0)?.into());
  }
  Ok(query.into())
}

// Arrange the Rust-owned resources in the same closure order as Java's IOUtils.close.
fn close_index<R: Rng + ?Sized>(
  reader: DefaultCRReaderShared,
  writer: RandomIndexWriter<DirEnum>,
  dir: Arc<DirEnum>,
  mut analyzer: Arc<MockAnalyzer>,
  random: &mut R,
) -> Result<()> {
  let resources: [Box<dyn FnOnce() -> Result<()> + '_>; 4] = [
    Box::new(move || reader.close()),
    Box::new(move || writer.close(random)),
    Box::new(move || dir.close()),
    Box::new(move || {
      Arc::get_mut(&mut analyzer)
        .expect("the reader and writer released their analyzer references")
        .close()
    }),
  ];
  IOUtils::close_with(resources, |close| close())
}
