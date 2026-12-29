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

use super::span_test_util::{
  span_not_query, span_not_query_with_pre_post, span_or_query, span_term_query,
};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Tests Spans (v2).
struct TestSpansEnum;

const FIELD: &str = "field";
static SEARCHER: LazyLock<DefaultIndexSearchCR> =
  LazyLock::new(|| TestSpansEnum::before_class().expect("failed to initialize TestSpansEnum"));

impl TestSpansEnum {
  fn before_class() -> Result<DefaultIndexSearchCR> {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let analyzer = MockAnalyzer::new(&mut random);
    let mut config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    config.set_max_buffered_docs(TestUtil::next_int(&mut random, 100, 1000));
    config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let writer = RandomIndexWriter::with_config(&mut random, directory, config);
    // Leave the optional writer diagnostics to standard output disabled.
    let mut field_to_type = HashMap::new();

    for number in 0..10 {
      let mut doc = Document::new();
      doc.add(new_text_field(
        &mut random,
        FIELD,
        English::int_to_english(number),
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document(&mut random, doc)?;
    }
    for number in 100..110 {
      // Document IDs 10 through 19 represent the numbers 100 through 109.
      let mut doc = Document::new();
      doc.add(new_text_field(
        &mut random,
        FIELD,
        English::int_to_english(number),
        Store::Yes,
        &mut field_to_type,
      )?);
      writer.add_document(&mut random, doc)?;
    }

    let reader = writer.get_reader(&mut random)?;
    let searcher = new_searcher(&mut random, reader)?;
    writer.close(&mut random)?;
    Ok(searcher)
  }

  fn check_hits(query: Query, results: &[i32]) -> Result<()> {
    CheckHits::check_hits(&mut random(), query, FIELD, &*SEARCHER, results)
  }

  #[allow(dead_code)]
  fn span_tq(term: &str) -> SpanQueryEnum {
    span_term_query(FIELD, term)
  }
}

#[test]
fn test_spans_enum_or_1() -> Result<()> {
  TestSpansEnum::check_hits(
    span_or_query(FIELD, &["one", "two"])?.into(),
    &[1, 2, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19],
  )
}

#[test]
fn test_spans_enum_or_2() -> Result<()> {
  TestSpansEnum::check_hits(
    span_or_query(FIELD, &["one", "eleven"])?.into(),
    &[1, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19],
  )
}

#[test]
fn test_spans_enum_or_3() -> Result<()> {
  TestSpansEnum::check_hits(span_or_query(FIELD, &["twelve", "eleven"])?.into(), &[])
}

#[test]
fn test_spans_enum_or_not_1() -> Result<()> {
  TestSpansEnum::check_hits(
    span_not_query(
      span_or_query(FIELD, &["one", "two"])?,
      span_term_query(FIELD, "one"),
    )?
    .into(),
    &[2, 12],
  )
}

#[test]
fn test_spans_enum_not_before_after_1() -> Result<()> {
  // Include all "one hundred ..." documents.
  TestSpansEnum::check_hits(
    span_not_query(
      span_term_query(FIELD, "hundred"),
      span_term_query(FIELD, "one"),
    )?
    .into(),
    &[10, 11, 12, 13, 14, 15, 16, 17, 18, 19],
  )
}

#[test]
fn test_spans_enum_not_before_after_2() -> Result<()> {
  // Exclude all "one hundred ..." documents.
  TestSpansEnum::check_hits(
    span_not_query_with_pre_post(
      span_term_query(FIELD, "hundred"),
      span_term_query(FIELD, "one"),
      1,
      0,
    )?
    .into(),
    &[],
  )
}

#[test]
fn test_spans_enum_not_before_after_3() -> Result<()> {
  // Exclude "one hundred one".
  TestSpansEnum::check_hits(
    span_not_query_with_pre_post(
      span_term_query(FIELD, "hundred"),
      span_term_query(FIELD, "one"),
      0,
      1,
    )?
    .into(),
    &[10, 12, 13, 14, 15, 16, 17, 18, 19],
  )
}
