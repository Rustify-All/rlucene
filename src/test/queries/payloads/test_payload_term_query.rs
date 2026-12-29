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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::bytes_ref::BytesRef;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::{BooleanClause, Occur};
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::collection_statistics::CollectionStatistics;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::explanation::Explanation;
use crate::core::search::query::Query;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::similarities_impl::tf_idf_similarity::{
  TFIDFSimilarity, TFIDFSimilarityBase, TFIDFSubEnum,
};
use crate::core::search::term_statistics::TermStatistics;
use crate::core::store::directory::DirEnum;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::Result;
use crate::queries::payloads::average_payload_function::AveragePayloadFunction;
use crate::queries::payloads::max_payload_function::MaxPayloadFunction;
use crate::queries::payloads::payload_decoder::PayloadDecoder;
use crate::queries::payloads::payload_score_query::PayloadScoreQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::queries::span::span_weight::Postings;
use crate::queries::span::spans::{NO_MORE_POSITIONS, Spans};
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::search::similarity::{SearchSimilarity, search_similarity};
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  get_only_leaf_reader, new_directory_shared, new_index_writer_config_with_analyzer,
  new_log_merge_policy, new_searcher_with_similarity, new_text_field, random,
};
use crate::test_framework::core::util::{DefaultCRReader, DefaultIndexSearchLR};
use std::collections::HashMap;
use std::sync::Arc;

struct TestPayloadTermQuery {
  searcher: DefaultIndexSearchLR<SearchSimilarity>,
  reader: DefaultCRReader,
  directory: Arc<DirEnum>,
}

const PAYLOAD_FIELD: [u8; 1] = [1];
const PAYLOAD_MULTI_FIELD1: [u8; 1] = [2];
const PAYLOAD_MULTI_FIELD2: [u8; 1] = [4];

struct PayloadAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl PayloadAnalyzer {
  fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::per_field(),
    }
  }
}

impl Analyzer for PayloadAnalyzer {
  fn create_components(&self, field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
    let filter = PayloadFilter::new(tokenizer, field_name);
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
  field_name: String,
  num_seen: i32,
}

impl<TS: TokenStream<Attrs = Attributes>> PayloadFilter<TS> {
  fn new(mut input: TS, field_name: &str) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Payload]);
    Self {
      token_filter_base: TokenFilterBase::new(input),
      field_name: field_name.to_owned(),
      num_seen: 0,
    }
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenStream for PayloadFilter<TS> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    let has_next = self.token_filter_base.input.increment_token()?;
    if has_next {
      if self.field_name == "field" {
        self
          .get_attribute_source_mut()
          .set_payload(Some(BytesRef::from_bytes(PAYLOAD_FIELD.to_vec())))?;
      } else if self.field_name == "multiField" {
        let payload = if self.num_seen % 2 == 0 {
          PAYLOAD_MULTI_FIELD1
        } else {
          PAYLOAD_MULTI_FIELD2
        };
        self
          .get_attribute_source_mut()
          .set_payload(Some(BytesRef::from_bytes(payload.to_vec())))?;
        self.num_seen += 1;
      }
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

impl TestPayloadTermQuery {
  // Each test owns its fixture and closes its resources at the end.
  fn before_class() -> Result<Self> {
    let mut random = random();
    let similarity = TFIDFSimilarity::new(TFIDFSubEnum::custom(BoostingSimilarity));
    let directory = new_directory_shared(&mut random)?;
    let analyzer: Box<dyn Analyzer> = Box::new(PayloadAnalyzer::new());
    let mut config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);

    // Leave writer diagnostics disabled.
    let mut field_to_type = HashMap::new();
    for i in 0..1000 {
      let mut doc = Document::new();
      let text = English::int_to_english(i);
      let no_payload_field = new_text_field(
        &mut random,
        PayloadHelper::NO_PAYLOAD_FIELD,
        text.as_str(),
        Store::Yes,
        &mut field_to_type,
      )?;
      // Use the default boost for the field without payloads.
      doc.add(no_payload_field);
      doc.add(new_text_field(
        &mut random,
        "field",
        text.as_str(),
        Store::Yes,
        &mut field_to_type,
      )?);
      doc.add(new_text_field(
        &mut random,
        "multiField",
        format!("{text}  {text}"),
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document_with_similarity(&mut random, doc, &similarity)?;
    }
    writer.force_merge(&mut random, 1)?;
    let reader = writer.get_reader(&mut random)?;
    writer.close(&mut random)?;

    let searcher = new_searcher_with_similarity(
      &mut random,
      get_only_leaf_reader(&reader)?,
      search_similarity(similarity),
    )?;
    Ok(Self {
      searcher,
      reader,
      directory,
    })
  }

  fn after_class(self) -> Result<()> {
    drop(self.searcher);
    self.reader.close()?;
    drop(self.reader);
    self.directory.close()
  }
}

#[test]
fn test() -> Result<()> {
  let test = TestPayloadTermQuery::before_class()?;
  let searcher = &test.searcher;
  let query: SpanQueryEnum = PayloadScoreQuery::new(
    SpanTermQuery::new(Term::from_text("field", "seventy")).into(),
    MaxPayloadFunction,
    PayloadDecoder::FLOAT_DECODER,
  )
  .into();
  let hits = searcher.search(query.clone(), 100)?;
  assert_eq!(100, hits.total_hits.value());

  // They should all have the exact same score, because they all contain seventy once,
  // and we set all the other similarity factors to be 1.
  for doc in &hits.score_docs {
    assert_eq!(1.0, doc.score);
  }
  CheckHits::check_explanations_with_deep(
    &query.clone().into(),
    PayloadHelper::FIELD,
    searcher,
    true,
  )?;
  let spans = query
    .create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?;
  assert!(spans.is_some(), "spans is null and it shouldn't be");
  /* let score = hits.score_docs[0].score;
  for doc in &hits.score_docs[1..] {
    assert_eq!(score, doc.score, "scores are not equal and they should be");
  } */
  drop(spans);
  test.after_class()
}

#[test]
fn test_query() -> Result<()> {
  let test = TestPayloadTermQuery::before_class()?;
  let boosting_func_term_query: Query = PayloadScoreQuery::new(
    SpanTermQuery::new(Term::from_text(PayloadHelper::MULTI_FIELD, "seventy")).into(),
    MaxPayloadFunction,
    PayloadDecoder::FLOAT_DECODER,
  )
  .into();
  QueryUtils::check_from_query(&boosting_func_term_query);

  let span_term_query: Query =
    SpanTermQuery::new(Term::from_text(PayloadHelper::MULTI_FIELD, "seventy")).into();
  assert_eq!(
    boosting_func_term_query.eq(&span_term_query),
    span_term_query.eq(&boosting_func_term_query)
  );

  let boosting_func_term_query2: Query = PayloadScoreQuery::new(
    SpanTermQuery::new(Term::from_text(PayloadHelper::MULTI_FIELD, "seventy")).into(),
    AveragePayloadFunction,
    PayloadDecoder::FLOAT_DECODER,
  )
  .into();
  QueryUtils::check_unequal(&boosting_func_term_query, &boosting_func_term_query2);
  test.after_class()
}

#[test]
fn test_multiple_matches_per_doc() -> Result<()> {
  let test = TestPayloadTermQuery::before_class()?;
  let searcher = &test.searcher;
  let query: SpanQueryEnum = PayloadScoreQuery::new(
    SpanTermQuery::new(Term::from_text(PayloadHelper::MULTI_FIELD, "seventy")).into(),
    MaxPayloadFunction,
    PayloadDecoder::FLOAT_DECODER,
  )
  .into();
  let hits = searcher.search(query.clone(), 100)?;
  assert_eq!(100, hits.total_hits.value());

  // Each number contains "seventy" once, and multiField repeats it twice.
  // All other similarity factors are 1, so only the payloads affect the score.
  // There should be exactly 10 items that score a 4, all the rest should score a 2.
  // The 10 items are 70 + i*100 where i in [0-9].
  let mut num_tens = 0;
  for doc in &hits.score_docs {
    if doc.doc % 10 == 0 {
      num_tens += 1;
      assert_eq!(4.0, doc.score);
    } else {
      assert_eq!(2.0, doc.score);
    }
  }
  assert_eq!(10, num_tens);
  CheckHits::check_explanations_with_deep(&query.clone().into(), "field", searcher, true)?;
  let mut spans = query
    .create_weight(searcher, &ScoreMode::CompleteNoScores, 1.0)?
    .get_spans(&searcher.get_leaf_contexts()?[0], Postings::Positions)?
    .expect("spans is null and it shouldn't be");
  // There should be two matches per document.
  let mut count = 0;
  // 100 hits times 2 matches per hit, we should have 200 in count.
  while spans.next_doc()? != NO_MORE_DOCS {
    while spans.next_start_position()? != NO_MORE_POSITIONS {
      count += 1;
    }
  }
  assert_eq!(200, count);
  drop(spans);
  test.after_class()
}

#[test]
fn test_no_match() -> Result<()> {
  let test = TestPayloadTermQuery::before_class()?;
  let query = PayloadScoreQuery::new(
    SpanTermQuery::new(Term::from_text(PayloadHelper::FIELD, "junk")).into(),
    MaxPayloadFunction,
    PayloadDecoder::FLOAT_DECODER,
  );
  let hits = test.searcher.search(query, 100)?;
  assert_eq!(0, hits.total_hits.value());
  test.after_class()
}

#[test]
fn test_no_payload() -> Result<()> {
  let test = TestPayloadTermQuery::before_class()?;
  let searcher = &test.searcher;
  let q1 = PayloadScoreQuery::new(
    SpanTermQuery::new(Term::from_text(PayloadHelper::NO_PAYLOAD_FIELD, "zero")).into(),
    MaxPayloadFunction,
    PayloadDecoder::FLOAT_DECODER,
  );
  let q2 = PayloadScoreQuery::new(
    SpanTermQuery::new(Term::from_text(PayloadHelper::NO_PAYLOAD_FIELD, "foo")).into(),
    MaxPayloadFunction,
    PayloadDecoder::FLOAT_DECODER,
  );
  let c1 = BooleanClause::new(q1, Occur::Must);
  let c2 = BooleanClause::new(q2, Occur::MustNot);
  let mut query = BooleanQueryBuilder::new();
  query.add_clause(c1)?;
  query.add_clause(c2)?;
  let hits = searcher.search(query.clone().build(), 100)?;
  assert_eq!(1, hits.total_hits.value());
  let results = [0]; // Only document 0 should match.
  CheckHits::check_hit_collector(
    &mut random(),
    query.build().into(),
    PayloadHelper::NO_PAYLOAD_FIELD,
    searcher,
    &results,
  )?;
  test.after_class()
}

struct BoostingSimilarity;

impl TFIDFSimilarityBase for BoostingSimilarity {
  // Make everything else 1 so we see the effect of the payload.
  fn length_norm(&self, _length: i32) -> f32 {
    1.0
  }

  fn idf(&self, _doc_freq: i64, _doc_count: i64) -> f32 {
    1.0
  }

  fn tf(&self, freq: f32) -> f32 {
    if freq == 0.0 { 0.0 } else { 1.0 }
  }

  fn idf_explain(
    &self,
    collection_stats: &CollectionStatistics,
    term_stats: &TermStatistics,
  ) -> Explanation {
    classic_similarity::idf_explain(self, collection_stats, term_stats)
  }
}
