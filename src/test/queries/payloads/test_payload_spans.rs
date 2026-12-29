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

use super::payload_helper::PayloadHelper;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::{ReaderEnum, StringReader};
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::text_field::TextField;
use crate::core::index::bytes_ref::{BytesRef, BytesRefValue};
use crate::core::index::index_reader::IndexReader;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::query::QueryBase;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::similarities_impl::tf_idf_similarity::TFIDFSimilarity;
use crate::core::store::directory::DirEnum;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_collector::SpanCollector;
use crate::queries::span::span_first_query::SpanFirstQuery;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_not_query::SpanNotQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::similarity::SearchSimilarity;
use crate::test_framework::core::util::lucene_test_case::{
  get_only_leaf_reader, new_directory_shared, new_index_writer_config_with_analyzer,
  new_searcher_with_wrap, new_text_field, random,
};
use crate::test_framework::core::util::{DefaultIndexSearchCR, DefaultIndexSearchLR};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

struct TestPayloadSpans {
  searcher: DefaultIndexSearchLR<SearchSimilarity>,
  similarity: Arc<TFIDFSimilarity>,
  helper: PayloadHelper,
}

impl TestPayloadSpans {
  fn set_up() -> Result<Self> {
    let similarity = Arc::new(classic_similarity::new());
    let (helper, searcher) = PayloadHelper::set_up(&mut random(), similarity.clone(), 1000)?;
    Ok(Self {
      searcher,
      similarity,
      helper,
    })
  }

  fn tear_down(&self) -> Result<()> {
    self.helper.tear_down()
  }
}

#[test]
fn test_span_term_query() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let searcher = &test.searcher;
  let stq = SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "seventy"));
  let spans = stq
    .create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?;
  assert!(spans.is_some(), "spans is null and it shouldn't be");
  check_spans(spans, 100, 1, 1, 1)?;

  let stq = SpanTermQuery::new(Term::from_text(PayloadHelper::NO_PAYLOAD_FIELD, "seventy"));
  let spans = stq
    .create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?;
  assert!(spans.is_some(), "spans is null and it shouldn't be");
  check_spans(spans, 100, 0, 0, 0)?;
  test.tear_down()
}

#[test]
fn test_span_first() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let searcher = &test.searcher;
  let match_query = SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "one"));
  let sfq = SpanFirstQuery::new(match_query.into(), 2);
  let spans = sfq
    .create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?;
  check_spans(spans, 109, 1, 1, 1)?;
  // Test more complicated subclause
  let clauses = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "one")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "hundred")).into(),
  ];
  let match_query = SpanNearQuery::new(clauses.clone(), 0, true)?;
  let sfq = SpanFirstQuery::new(match_query.into(), 2);
  check_spans(
    sfq
      .create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?,
    100,
    2,
    1,
    1,
  )?;

  let match_query = SpanNearQuery::new(clauses, 0, false)?;
  let sfq = SpanFirstQuery::new(match_query.into(), 2);
  check_spans(
    sfq
      .create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?,
    100,
    2,
    1,
    1,
  )?;
  test.tear_down()
}

#[test]
fn test_span_not() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let clauses = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "one")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "three")).into(),
  ];
  let spq = SpanNearQuery::new(clauses, 5, true)?;
  let snq = SpanNotQuery::new(
    spq.into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "two")).into(),
  )?;

  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let analyzer: Box<dyn Analyzer> = Box::new(PayloadAnalyzer::default());
  let config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);

  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    PayloadHelper::FIELD,
    "one two three one four three",
    Store::Yes,
    &mut HashMap::new(),
  )?);
  writer.add_document_with_similarity(&mut random, doc, test.similarity.as_ref())?;
  let reader = writer.get_reader(&mut random)?;
  let leaf = get_only_leaf_reader(&reader)?;
  writer.close(&mut random)?;

  let searcher = new_searcher_with_wrap(&mut random, leaf, false)?;
  check_spans_with_payload_counts(
    snq
      .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
      .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
      .expect("expected spans"),
    1,
    &[2],
  )?;
  reader.close()?;
  directory.close()?;
  test.tear_down()
}

#[test]
fn test_nested_spans() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let (searcher, directory) = test.get_searcher()?;
  let stq = SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "mark"));
  let spans = stq
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?;
  assert!(spans.is_none());

  let clauses = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "rr")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "yy")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "xx")).into(),
  ];
  let span_near_query = SpanNearQuery::new(clauses, 12, false)?;
  let spans = span_near_query
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("spans is null and it shouldn't be");
  check_spans_with_payload_counts(spans, 2, &[3, 3])?;

  let clauses = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "xx")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "rr")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "yy")).into(),
  ];
  let span_near_query = SpanNearQuery::new(clauses, 6, true)?;
  let spans = span_near_query
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("spans is null and it shouldn't be");
  check_spans_with_payload_counts(spans, 1, &[3])?;

  let clauses = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "xx")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "rr")).into(),
  ];
  let span_near_query = SpanNearQuery::new(clauses, 6, true)?;
  // xx within 6 of rr
  let clauses2 = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "yy")).into(),
    span_near_query.into(),
  ];
  let nested_span_near_query = SpanNearQuery::new(clauses2, 6, false)?;

  // yy within 6 of xx within 6 of rr
  let spans = nested_span_near_query
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("spans is null and it shouldn't be");
  check_spans_with_payload_counts(spans, 2, &[3, 3])?;
  searcher.get_index_reader().close()?;
  directory.close()?;
  test.tear_down()
}

#[test]
fn test_first_clause_without_payload() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let (searcher, directory) = test.get_searcher()?;

  let clauses = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "nopayload")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "qq")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "ss")).into(),
  ];
  let span_near_query = SpanNearQuery::new(clauses, 6, true)?;

  let clauses2 = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "pp")).into(),
    span_near_query.into(),
  ];
  let snq = SpanNearQuery::new(clauses2, 6, false)?;

  let clauses3 = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "np")).into(),
    snq.into(),
  ];
  let nested_span_near_query = SpanNearQuery::new(clauses3, 6, false)?;
  let spans = nested_span_near_query
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("spans is null and it shouldn't be");
  check_spans_with_payload_counts(spans, 1, &[3])?;
  searcher.get_index_reader().close()?;
  directory.close()?;
  test.tear_down()
}

#[test]
fn test_heavily_nested_span_query() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let (searcher, directory) = test.get_searcher()?;

  let clauses = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "one")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "two")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "three")).into(),
  ];
  let span_near_query = SpanNearQuery::new(clauses, 5, true)?;

  let clauses = [
    span_near_query.into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "five")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "six")).into(),
  ];
  let span_near_query2 = SpanNearQuery::new(clauses, 6, true)?;

  let clauses2 = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "eleven")).into(),
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "ten")).into(),
  ];
  let span_near_query3 = SpanNearQuery::new(clauses2, 2, false)?;

  let clauses3 = [
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "nine")).into(),
    span_near_query2.into(),
    span_near_query3.into(),
  ];
  let nested_span_near_query = SpanNearQuery::new(clauses3, 6, false)?;

  let spans = nested_span_near_query
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("spans is null and it shouldn't be");
  check_spans_with_payload_counts(spans, 2, &[8, 8])?;
  searcher.get_index_reader().close()?;
  directory.close()?;
  test.tear_down()
}

#[test]
fn test_shrink_to_after_shortest_match() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let analyzer: Box<dyn Analyzer> = Box::new(TestPayloadAnalyzer::default());
  let config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);

  let mut doc = Document::new();
  doc.add(TextField::from_reader(
    "content",
    StringReader::new("a b c d e f g h i j a k"),
  )?);
  writer.add_document(&mut random, doc)?;
  let reader = writer.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, get_only_leaf_reader(&reader)?, false)?;
  writer.close(&mut random)?;

  let stq1 = SpanTermQuery::new(Term::from_text("content", "a"));
  let stq2 = SpanTermQuery::new(Term::from_text("content", "k"));
  let sqs = [stq1.into(), stq2.into()];
  let snq = SpanNearQuery::new(sqs, 1, true)?;
  let mut collector = VerifyingCollector::default();
  let mut spans = snq
    .clone()
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("expected payload spans");

  let top_docs = searcher.search(snq, 1)?;
  let mut payload_set = HashSet::new();
  for _ in &top_docs.score_docs {
    while spans.next_doc()? != NO_MORE_DOCS {
      while spans.next_start_position()? != NO_MORE_POSITIONS {
        collector.reset();
        spans.collect(&mut collector)?;
        for payload in &collector.payloads {
          payload_set.insert(Term::get_string(payload)?.into_owned());
        }
      }
    }
  }
  assert_eq!(2, payload_set.len());
  assert!(payload_set.contains("a:Noise:10"));
  assert!(payload_set.contains("k:Noise:11"));
  reader.close()?;
  directory.close()?;
  test.tear_down()
}

#[test]
fn test_shrink_to_after_shortest_match2() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let analyzer: Box<dyn Analyzer> = Box::new(TestPayloadAnalyzer::default());
  let config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);

  let mut doc = Document::new();
  doc.add(TextField::from_reader(
    "content",
    StringReader::new("a b a d k f a h i k a k"),
  )?);
  writer.add_document(&mut random, doc)?;
  let reader = writer.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, get_only_leaf_reader(&reader)?, false)?;
  writer.close(&mut random)?;

  let stq1 = SpanTermQuery::new(Term::from_text("content", "a"));
  let stq2 = SpanTermQuery::new(Term::from_text("content", "k"));
  let sqs = [stq1.into(), stq2.into()];
  let snq = SpanNearQuery::new(sqs, 0, true)?;
  let mut collector = VerifyingCollector::default();
  let mut spans = snq
    .clone()
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("expected payload spans");

  let top_docs = searcher.search(snq, 1)?;
  let mut payload_set = HashSet::new();
  for _ in &top_docs.score_docs {
    while spans.next_doc()? != NO_MORE_DOCS {
      while spans.next_start_position()? != NO_MORE_POSITIONS {
        collector.reset();
        spans.collect(&mut collector)?;
        for payload in &collector.payloads {
          payload_set.insert(Term::get_string(payload)?.into_owned());
        }
      }
    }
  }
  assert_eq!(2, payload_set.len());
  assert!(payload_set.contains("a:Noise:10"));
  assert!(payload_set.contains("k:Noise:11"));
  reader.close()?;
  directory.close()?;
  test.tear_down()
}

#[test]
fn test_shrink_to_after_shortest_match3() -> Result<()> {
  let test = TestPayloadSpans::set_up()?;
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let analyzer: Box<dyn Analyzer> = Box::new(TestPayloadAnalyzer::default());
  let config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);

  let mut doc = Document::new();
  doc.add(TextField::from_reader(
    "content",
    StringReader::new("j k a l f k k p a t a k l k t a"),
  )?);
  writer.add_document(&mut random, doc)?;
  let reader = writer.get_reader(&mut random)?;
  let searcher = new_searcher_with_wrap(&mut random, get_only_leaf_reader(&reader)?, false)?;
  writer.close(&mut random)?;

  let stq1 = SpanTermQuery::new(Term::from_text("content", "a"));
  let stq2 = SpanTermQuery::new(Term::from_text("content", "k"));
  let sqs = [stq1.into(), stq2.into()];
  let snq = SpanNearQuery::new(sqs, 0, true)?;
  let mut spans = snq
    .clone()
    .create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Payloads)?
    .expect("expected payload spans");

  let top_docs = searcher.search(snq, 1)?;
  let mut payload_set = HashSet::new();
  let mut collector = VerifyingCollector::default();
  for _ in &top_docs.score_docs {
    while spans.next_doc()? != NO_MORE_DOCS {
      while spans.next_start_position()? != NO_MORE_POSITIONS {
        collector.reset();
        spans.collect(&mut collector)?;
        for payload in &collector.payloads {
          payload_set.insert(Term::get_string(payload)?.into_owned());
        }
      }
    }
  }
  assert_eq!(2, payload_set.len());
  if cfg!(feature = "test_log_verbose") {
    for payload in &payload_set {
      println!("match:{payload}");
    }
  }
  assert!(payload_set.contains("a:Noise:10"));
  assert!(payload_set.contains("k:Noise:11"));
  reader.close()?;
  directory.close()?;
  test.tear_down()
}

#[derive(Default)]
struct VerifyingCollector {
  payloads: Vec<BytesRef<Vec<u8>>>,
}

impl SpanCollector for VerifyingCollector {
  fn collect_leaf<P: PostingsEnum>(
    &mut self,
    postings: &mut P,
    _position: i32,
    _term: &Term,
  ) -> Result<()> {
    if let Some(payload) = postings.get_payload()? {
      self.payloads.push(payload.into_owned());
    }
    Ok(())
  }

  fn reset(&mut self) {
    self.payloads.clear();
  }
}

impl VerifyingCollector {
  fn verify(&self, expected_length: usize, expected_first_byte: u8) {
    for payload in &self.payloads {
      assert_eq!(expected_length, payload.length, "Incorrect payload length");
      assert_eq!(
        expected_first_byte, payload.bytes[0],
        "Incorrect first byte"
      );
    }
  }
}

fn check_spans<S: Spans>(
  spans: Option<S>,
  expected_num_spans: usize,
  expected_num_payloads: usize,
  expected_payload_length: usize,
  expected_first_byte: u8,
) -> Result<()> {
  let mut spans = spans.expect("spans is null and it shouldn't be");
  // Each position match should have a span associated with it. With just one underlying
  // term query there should only be one entry in the span.
  let mut collector = VerifyingCollector::default();
  let mut seen = 0;
  while spans.next_doc()? != NO_MORE_DOCS {
    while spans.next_start_position()? != NO_MORE_POSITIONS {
      collector.reset();
      spans.collect(&mut collector)?;
      collector.verify(expected_payload_length, expected_first_byte);
      assert_eq!(
        expected_num_payloads,
        collector.payloads.len(),
        "expectedNumPayloads"
      );
      seen += 1;
    }
  }
  assert_eq!(expected_num_spans, seen, "expectedNumSpans");
  Ok(())
}

impl TestPayloadSpans {
  fn get_searcher(&self) -> Result<(DefaultIndexSearchCR, Arc<DirEnum>)> {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let docs = [
      "xx rr yy mm  pp",
      "xx yy mm rr pp",
      "nopayload qq ss pp np",
      "one two three four five six seven eight nine ten eleven",
      "nine one two three four five six seven eight eleven ten",
    ];
    let analyzer: Box<dyn Analyzer> = Box::new(PayloadAnalyzer::default());
    let config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);

    let mut field_to_type = HashMap::new();
    for doc_text in docs {
      let mut doc = Document::new();
      doc.add(new_text_field(
        &mut random,
        PayloadHelper::FIELD,
        doc_text,
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document_with_similarity(&mut random, doc, self.similarity.as_ref())?;
    }

    writer.force_merge(&mut random, 1)?;
    let close_index_reader = writer.get_reader(&mut random)?;
    writer.close(&mut random)?;

    let searcher = new_searcher_with_wrap(&mut random, close_index_reader, false)?;
    Ok((searcher, directory))
  }
}

fn check_spans_with_payload_counts<S: Spans>(
  mut spans: S,
  num_spans: usize,
  num_payloads: &[usize],
) -> Result<()> {
  let mut cnt = 0;
  let mut collector = VerifyingCollector::default();
  while spans.next_doc()? != NO_MORE_DOCS {
    while spans.next_start_position()? != NO_MORE_POSITIONS {
      if cfg!(feature = "test_log_verbose") {
        println!("\nSpans Dump --");
      }
      collector.reset();
      spans.collect(&mut collector)?;
      assert_eq!(num_payloads[cnt], collector.payloads.len(), "payload size");
      cnt += 1;
    }
  }
  assert_eq!(num_spans, cnt, "expected numSpans");
  Ok(())
}

#[derive(Default)]
struct PayloadAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for PayloadAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
    let filter = PayloadFilter::new(tokenizer);
    Ok(TokenStreamComponents::new(
      Box::new(filter) as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(PayloadAnalyzer);

struct PayloadFilter<TS> {
  token_filter_base: TokenFilterBase<TS>,
  entities: HashSet<&'static str>,
  nopayload: HashSet<&'static str>,
  pos: i32,
}

impl<TS: TokenStream<Attrs = Attributes>> PayloadFilter<TS> {
  fn new(mut input: TS) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::PositionIncrement,
        AttributeKey::Payload,
      ]);
    Self {
      token_filter_base: TokenFilterBase::new(input),
      entities: HashSet::from(["xx", "one"]),
      nopayload: HashSet::from(["nopayload", "np"]),
      pos: 0,
    }
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenStream for PayloadFilter<TS> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      let token = self.get_attribute_source().to_string();
      if !self.nopayload.contains(token.as_str()) {
        let payload = if self.entities.contains(token.as_str()) {
          format!("{token}:Entity:{}", self.pos)
        } else {
          format!("{token}:Noise:{}", self.pos)
        };
        self
          .get_attribute_source_mut()
          .set_payload(Some(BytesRef::from_bytes(payload.into_bytes())))?;
      }
      self.pos += self.get_attribute_source().get_position_increment()?;
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()?;
    self.pos = 0;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.token_filter_base.end()
  }

  fn set_reader(&mut self, reader: ReaderEnum) -> Result<()> {
    self.token_filter_base.set_reader(reader)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.token_filter_base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.token_filter_base.get_attribute_source_mut()
  }
}

impl<TS: TokenStream<Attrs = Attributes>> Closeable for PayloadFilter<TS> {
  fn close(&mut self) -> Result<()> {
    self.token_filter_base.close()
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenFilter for PayloadFilter<TS> {}

#[derive(Default)]
struct TestPayloadAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for TestPayloadAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
    let filter = PayloadFilter::new(tokenizer);
    Ok(TokenStreamComponents::new(
      Box::new(filter) as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(TestPayloadAnalyzer);
