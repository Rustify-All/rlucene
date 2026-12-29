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

use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::bytes_ref::BytesRef;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::no_merge_policy::NoMergePolicy;
use crate::core::index::term::Term;
use crate::core::search::collection_statistics::CollectionStatistics;
use crate::core::search::explanation::Explanation;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::similarities_impl::tf_idf_similarity::{
  TFIDFSimilarity, TFIDFSimilarityBase, TFIDFSubEnum,
};
use crate::core::search::term_statistics::TermStatistics;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::queries::payloads::average_payload_function::AveragePayloadFunction;
use crate::queries::payloads::max_payload_function::MaxPayloadFunction;
use crate::queries::payloads::min_payload_function::MinPayloadFunction;
use crate::queries::payloads::payload_decoder::PayloadDecoder;
use crate::queries::payloads::payload_function::PayloadFunctionEnum;
use crate::queries::payloads::payload_score_query::PayloadScoreQuery;
use crate::queries::span::span_containing_query::SpanContainingQuery;
use crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::search::similarity::{SearchSimilarity, search_similarity};
use crate::test_framework::core::util::DefaultIndexSearchCRShared;
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_searcher_with_similarity,
  new_text_field, random,
};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

struct TestPayloadScoreQuery;

impl TestPayloadScoreQuery {
  fn check_query<F>(
    query: SpanQueryEnum,
    function: F,
    expected_docs: &[i32],
    expected_scores: &[f32],
  ) -> Result<()>
  where
    F: Into<PayloadFunctionEnum>,
  {
    Self::check_query_with_span_score(
      &SEARCHER,
      query,
      function,
      true,
      expected_docs,
      expected_scores,
    )
  }

  fn check_query_with_span_score<F>(
    searcher: &DefaultIndexSearchCRShared<SearchSimilarity>,
    query: SpanQueryEnum,
    function: F,
    include_span_score: bool,
    expected_docs: &[i32],
    expected_scores: &[f32],
  ) -> Result<()>
  where
    F: Into<PayloadFunctionEnum>,
  {
    assert_eq!(
      expected_docs.len(),
      expected_scores.len(),
      "Expected docs and scores arrays must be the same length!"
    );

    let query = PayloadScoreQuery::with_span_score(
      query,
      function,
      PayloadDecoder::FLOAT_DECODER,
      include_span_score,
    );
    let hits = searcher.search(query.clone(), expected_docs.len())?;

    assert_eq!(hits.score_docs.len(), expected_docs.len());
    for ((hit, &doc), &score) in hits
      .score_docs
      .iter()
      .zip(expected_docs)
      .zip(expected_scores)
    {
      assert_eq!(hit.doc, doc, "Unexpected hit in document {}", hit.doc);
      assert!(
        (score - hit.score).abs() <= 0.000_001,
        "Bad score in document {doc}: expected {score}, got {}",
        hit.score
      );
    }

    QueryUtils::check_from_searcher(&mut random(), query, searcher)
  }
}

#[test]
fn test_term_query() -> Result<()> {
  let query = SpanTermQuery::new(Term::from_text("field", "eighteen"));
  let functions: [PayloadFunctionEnum; 3] = [
    AveragePayloadFunction.into(),
    MaxPayloadFunction.into(),
    MinPayloadFunction.into(),
  ];
  for function in functions {
    TestPayloadScoreQuery::check_query(
      query.clone().into(),
      function,
      &[118, 218, 18],
      &[4.0, 4.0, 2.0],
    )?;
  }
  Ok(())
}

#[test]
fn test_or_query() -> Result<()> {
  let query = SpanOrQuery::new([
    SpanTermQuery::new(Term::from_text("field", "eighteen")).into(),
    SpanTermQuery::new(Term::from_text("field", "nineteen")).into(),
  ])?;
  let functions: [PayloadFunctionEnum; 3] = [
    AveragePayloadFunction.into(),
    MaxPayloadFunction.into(),
    MinPayloadFunction.into(),
  ];
  for function in functions {
    TestPayloadScoreQuery::check_query(
      query.clone().into(),
      function,
      &[118, 119, 218, 219, 18, 19],
      &[4.0, 4.0, 4.0, 4.0, 2.0, 2.0],
    )?;
  }
  Ok(())
}

#[test]
fn test_near_query() -> Result<()> {
  //    2     4
  // twenty  two
  //  2     4       4     4
  // one  hundred twenty two
  let query = SpanNearQuery::new(
    [
      SpanTermQuery::new(Term::from_text("field", "twenty")).into(),
      SpanTermQuery::new(Term::from_text("field", "two")).into(),
    ],
    0,
    true,
  )?;

  TestPayloadScoreQuery::check_query(
    query.clone().into(),
    MaxPayloadFunction,
    &[22, 122, 222],
    &[4.0, 4.0, 4.0],
  )?;
  TestPayloadScoreQuery::check_query(
    query.clone().into(),
    MinPayloadFunction,
    &[122, 222, 22],
    &[4.0, 4.0, 2.0],
  )?;
  TestPayloadScoreQuery::check_query(
    query.into(),
    AveragePayloadFunction,
    &[122, 222, 22],
    &[4.0, 4.0, 3.0],
  )
}

#[test]
fn test_nested_near_query() -> Result<()> {
  // (one OR hundred) NEAR (twenty two) ~ 1
  //  2        4              4     4
  // one    hundred        twenty two
  // two    hundred        twenty two
  let either = SpanOrQuery::new([
    SpanTermQuery::new(Term::from_text("field", "one")).into(),
    SpanTermQuery::new(Term::from_text("field", "hundred")).into(),
  ])?;
  let phrase = SpanNearQuery::new(
    [
      SpanTermQuery::new(Term::from_text("field", "twenty")).into(),
      SpanTermQuery::new(Term::from_text("field", "two")).into(),
    ],
    0,
    true,
  )?;
  let query = SpanNearQuery::new([either.into(), phrase.into()], 1, true)?;

  // Check that include_span_score makes a difference with ClassicSimilarity.
  // A separate searcher over the same reader keeps the shared fixture immutable.
  let reader = Arc::clone(SEARCHER.get_top_reader_context().reader());
  let searcher = new_searcher_with_similarity(
    &mut random(),
    reader,
    search_similarity(classic_similarity::new()),
  )?;
  TestPayloadScoreQuery::check_query_with_span_score(
    &searcher,
    query.clone().into(),
    MaxPayloadFunction,
    true,
    &[122, 222],
    &[20.901_257, 17.065_804],
  )?;
  TestPayloadScoreQuery::check_query_with_span_score(
    &searcher,
    query.clone().into(),
    MinPayloadFunction,
    true,
    &[222, 122],
    &[17.065_804, 10.450_628],
  )?;
  TestPayloadScoreQuery::check_query_with_span_score(
    &searcher,
    query.clone().into(),
    AveragePayloadFunction,
    true,
    &[122, 222],
    &[19.159_485, 17.065_804],
  )?;
  TestPayloadScoreQuery::check_query_with_span_score(
    &searcher,
    query.clone().into(),
    MaxPayloadFunction,
    false,
    &[122, 222],
    &[4.0, 4.0],
  )?;
  TestPayloadScoreQuery::check_query_with_span_score(
    &searcher,
    query.clone().into(),
    MinPayloadFunction,
    false,
    &[222, 122],
    &[4.0, 2.0],
  )?;
  TestPayloadScoreQuery::check_query_with_span_score(
    &searcher,
    query.into(),
    AveragePayloadFunction,
    false,
    &[222, 122],
    &[4.0, 3.666_666],
  )
}

#[test]
fn test_span_containing_query() -> Result<()> {
  // Match the ordered near span (one OR hundred) ... two with slop 2 when it contains "twenty".
  let either = SpanOrQuery::new([
    SpanTermQuery::new(Term::from_text("field", "one")).into(),
    SpanTermQuery::new(Term::from_text("field", "hundred")).into(),
  ])?;
  let near = SpanNearQuery::new(
    [
      either.into(),
      SpanTermQuery::new(Term::from_text("field", "two")).into(),
    ],
    2,
    true,
  )?;
  let query = SpanContainingQuery::new(
    near.into(),
    SpanTermQuery::new(Term::from_text("field", "twenty")).into(),
  )?;

  TestPayloadScoreQuery::check_query(
    query.clone().into(),
    AveragePayloadFunction,
    &[222, 122],
    &[4.0, 3.666_666],
  )?;
  TestPayloadScoreQuery::check_query(
    query.clone().into(),
    MaxPayloadFunction,
    &[122, 222],
    &[4.0, 4.0],
  )?;
  TestPayloadScoreQuery::check_query(query.into(), MinPayloadFunction, &[222, 122], &[4.0, 2.0])
}

#[test]
fn test_equality() {
  let first = SpanTermQuery::new(Term::from_text("field", "one"));
  let second = SpanTermQuery::new(Term::from_text("field", "two"));
  let min_function = MinPayloadFunction;
  let max_function = MaxPayloadFunction;
  let query1 = PayloadScoreQuery::with_span_score(
    first.clone().into(),
    min_function,
    PayloadDecoder::FLOAT_DECODER,
    true,
  );
  let query2 = PayloadScoreQuery::with_span_score(
    second.clone().into(),
    min_function,
    PayloadDecoder::FLOAT_DECODER,
    true,
  );
  let query3 = PayloadScoreQuery::with_span_score(
    second.clone().into(),
    max_function,
    PayloadDecoder::FLOAT_DECODER,
    true,
  );
  let query4 = PayloadScoreQuery::with_span_score(
    second.into(),
    max_function,
    PayloadDecoder::FLOAT_DECODER,
    false,
  );
  let query5 = PayloadScoreQuery::new(first.into(), min_function, PayloadDecoder::FLOAT_DECODER);

  assert_eq!(query1, query5);
  assert_ne!(query1, query2);
  assert_ne!(query1, query3);
  assert_ne!(query1, query4);
  assert_ne!(query2, query3);
  assert_ne!(query2, query4);
  assert_ne!(query3, query4);
}

#[test]
fn test_rewrite() -> Result<()> {
  let xyz = SpanMultiTermQueryWrapper::new(WildcardQuery::new(Term::from_text("field", "xyz*"))?);
  let query = PayloadScoreQuery::with_span_score(
    xyz.into(),
    AveragePayloadFunction,
    PayloadDecoder::FLOAT_DECODER,
    false,
  );

  // Without a successful rewrite this search would fail with "Rewrite first!".
  SEARCHER.search(query, 1)?;
  Ok(())
}

// The searcher keeps the shared reader and directory alive for the test process.
static SEARCHER: LazyLock<DefaultIndexSearchCRShared<SearchSimilarity>> = LazyLock::new(|| {
  TestPayloadScoreQuery::before_class().expect("failed to initialize TestPayloadScoreQuery")
});

const PAYLOAD2: [u8; 1] = [2];
const PAYLOAD4: [u8; 1] = [4];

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
  num_seen: i32,
}

impl<TS: TokenStream<Attrs = Attributes>> PayloadFilter<TS> {
  fn new(mut input: TS) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Payload]);
    Self {
      token_filter_base: TokenFilterBase::new(input),
      num_seen: 0,
    }
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenStream for PayloadFilter<TS> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.token_filter_base.input.increment_token()? {
      let payload = if self.num_seen % 4 == 0 {
        PAYLOAD2
      } else {
        PAYLOAD4
      };
      self
        .get_attribute_source_mut()
        .set_payload(Some(BytesRef::from_bytes(payload.to_vec())))?;
      self.num_seen += 1;
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.token_filter_base.reset()?;
    self.num_seen = 0;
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

impl TestPayloadScoreQuery {
  fn before_class() -> Result<DefaultIndexSearchCRShared<SearchSimilarity>> {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let analyzer: Box<dyn Analyzer> = Box::new(PayloadAnalyzer {
      stored_value: AnalyzerStoredValue::new(),
    });
    let mut config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    config.set_merge_policy(NoMergePolicy::default());
    let writer = RandomIndexWriter::with_config(&mut random, directory, config);
    // Leave writer diagnostics disabled.

    let mut field_to_type = HashMap::new();
    for i in 0..300 {
      let mut doc = Document::new();
      let text = English::int_to_english(i);
      let next_text = English::int_to_english(i + 1);
      doc.add(new_text_field(
        &mut random,
        "field",
        text.clone(),
        Store::Yes,
        &mut field_to_type,
      )?);
      doc.add(new_text_field(
        &mut random,
        "field2",
        format!("{text} {next_text}"),
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document(&mut random, doc)?;
    }
    let reader = Arc::new(writer.get_reader(&mut random)?);
    writer.close(&mut random)?;

    let similarity = TFIDFSimilarity::new(TFIDFSubEnum::custom(JustScorePayloadSimilarity));
    new_searcher_with_similarity(&mut random, reader, search_similarity(similarity))
  }
}

struct JustScorePayloadSimilarity;

impl TFIDFSimilarityBase for JustScorePayloadSimilarity {
  // Make everything else 1 so we see the effect of the payload.
  fn length_norm(&self, _length: i32) -> f32 {
    1.0
  }

  fn tf(&self, _freq: f32) -> f32 {
    1.0
  }

  // IDF used for phrase queries.
  fn idf_explain_from_multi_ts(
    &self,
    _collection_stats: &CollectionStatistics,
    _term_stats: &[TermStatistics],
  ) -> Explanation {
    Explanation::match_no_details(1.0f32, "Inexplicable")
  }

  fn idf_explain(
    &self,
    _collection_stats: &CollectionStatistics,
    _term_stats: &TermStatistics,
  ) -> Explanation {
    Explanation::match_no_details(1.0f32, "Inexplicable")
  }

  fn idf(&self, doc_freq: i64, doc_count: i64) -> f32 {
    classic_similarity::ClassicSimilarity.idf(doc_freq, doc_count)
  }
}
