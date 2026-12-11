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
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::index::bytes_ref::BytesRef;
use crate::core::index::term::Term;
use crate::core::search::query::Query;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;
use crate::queries::payloads::span_payload_check_query::{
  MatchOperation, PayloadType, SpanPayloadCheckQuery,
};
use crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_position_range_query::SpanPositionRangeQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE};
use crate::test_framework::core::analysis::simple_payload_filter::SimplePayloadFilter;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::Rng;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Basic tests for spans with payloads.
struct TestPayloadCheckQuery;

const FIELD: &str = "field";

// Rust's test harness has no after-class hook. The shared reader and directory
// stay open for the lifetime of the test process through the searcher.
static SEARCHER: LazyLock<DefaultIndexSearchCR> = LazyLock::new(|| {
  TestPayloadCheckQuery::before_class().expect("failed to initialize TestPayloadCheckQuery")
});

impl TestPayloadCheckQuery {
  fn before_class() -> Result<DefaultIndexSearchCR> {
    struct SimplePayloadAnalyzer {
      stored_value: AnalyzerStoredValue,
    }

    impl Analyzer for SimplePayloadAnalyzer {
      fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
        let tokenizer =
          MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
        let filter = SimplePayloadFilter::new(tokenizer);
        Ok(TokenStreamComponents::new(
          Box::new(filter) as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
          None,
        ))
      }

      fn stored_value(&self) -> &AnalyzerStoredValue {
        &self.stored_value
      }
    }

    crate::impl_analyzer_close!(SimplePayloadAnalyzer);

    let mut random = random();
    let analyzer: Box<dyn Analyzer> = Box::new(SimplePayloadAnalyzer {
      stored_value: AnalyzerStoredValue::new(),
    });
    let directory = new_directory_shared(&mut random)?;
    let mut config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    config.set_max_buffered_docs(TestUtil::next_int(&mut random, 100, 1000));
    config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let writer = RandomIndexWriter::with_config(&mut random, directory, config);

    let mut field_to_type = HashMap::new();
    for i in 0..2000 {
      let mut doc = Document::new();
      doc.add(new_text_field(
        &mut random,
        FIELD,
        English::int_to_english(i),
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

  fn check_hits<R: Rng + ?Sized>(random: &mut R, query: Query, results: &[i32]) -> Result<()> {
    CheckHits::check_hits(random, query, FIELD, &*SEARCHER, results)
  }
}

#[test]
fn test_span_payload_check() -> Result<()> {
  let mut random = random();
  let term1 = SpanTermQuery::new(Term::from_text(FIELD, "five"));
  let pay = BytesRef::from_string("pos: 5");
  let query = SpanPayloadCheckQuery::new(term1.clone().into(), vec![Some(pay)]);
  TestPayloadCheckQuery::check_hits(
    &mut random,
    query.clone().into(),
    &[
      1125, 1135, 1145, 1155, 1165, 1175, 1185, 1195, 1225, 1235, 1245, 1255, 1265, 1275, 1285,
      1295, 1325, 1335, 1345, 1355, 1365, 1375, 1385, 1395, 1425, 1435, 1445, 1455, 1465, 1475,
      1485, 1495, 1525, 1535, 1545, 1555, 1565, 1575, 1585, 1595, 1625, 1635, 1645, 1655, 1665,
      1675, 1685, 1695, 1725, 1735, 1745, 1755, 1765, 1775, 1785, 1795, 1825, 1835, 1845, 1855,
      1865, 1875, 1885, 1895, 1925, 1935, 1945, 1955, 1965, 1975, 1985, 1995,
    ],
  )?;
  assert!(SEARCHER.explain(query, 1125)?.get_value().to_f64().unwrap() > 0.0);

  let term2 = SpanTermQuery::new(Term::from_text(FIELD, "hundred"));
  let clauses = [term1.clone().into(), term2.clone().into()];
  let snq = SpanNearQuery::new(clauses, 0, true)?;
  let pay = BytesRef::from_string("pos: 0");
  let pay2 = BytesRef::from_string("pos: 1");
  let list = vec![Some(pay), Some(pay2)];
  let query = SpanPayloadCheckQuery::new(snq.into(), list);
  TestPayloadCheckQuery::check_hits(
    &mut random,
    query.into(),
    &[
      500, 501, 502, 503, 504, 505, 506, 507, 508, 509, 510, 511, 512, 513, 514, 515, 516, 517,
      518, 519, 520, 521, 522, 523, 524, 525, 526, 527, 528, 529, 530, 531, 532, 533, 534, 535,
      536, 537, 538, 539, 540, 541, 542, 543, 544, 545, 546, 547, 548, 549, 550, 551, 552, 553,
      554, 555, 556, 557, 558, 559, 560, 561, 562, 563, 564, 565, 566, 567, 568, 569, 570, 571,
      572, 573, 574, 575, 576, 577, 578, 579, 580, 581, 582, 583, 584, 585, 586, 587, 588, 589,
      590, 591, 592, 593, 594, 595, 596, 597, 598, 599,
    ],
  )?;

  let clauses = [
    term1.into(),
    term2.into(),
    SpanTermQuery::new(Term::from_text(FIELD, "five")).into(),
  ];
  let snq = SpanNearQuery::new(clauses, 0, true)?;
  let pay = BytesRef::from_string("pos: 0");
  let pay2 = BytesRef::from_string("pos: 1");
  let pay3 = BytesRef::from_string("pos: 2");
  let list = vec![Some(pay), Some(pay2), Some(pay3)];
  let query = SpanPayloadCheckQuery::new(snq.into(), list);
  TestPayloadCheckQuery::check_hits(&mut random, query.into(), &[505])
}

#[test]
fn test_inequality_payload_checks() -> Result<()> {
  let mut random = random();
  // Search for 'five' with either payload `pos: 0` or `pos: 1`.
  let term_five: SpanQueryEnum = SpanTermQuery::new(Term::from_text(FIELD, "five")).into();
  let term_fifty: SpanQueryEnum = SpanTermQuery::new(Term::from_text(FIELD, "fifty")).into();
  let payload_zero = Some(BytesRef::from_string("pos: 0"));
  let payload_one = Some(BytesRef::from_string("pos: 1"));
  let payload_two = Some(BytesRef::from_string("pos: 2"));
  let payload_three = Some(BytesRef::from_string("pos: 3"));
  let payload_four = Some(BytesRef::from_string("pos: 4"));
  let payload_five = Some(BytesRef::from_string("pos: 5"));

  // Matches 'five' with payload `pos: 1`.
  let string_eq1 = SpanPayloadCheckQuery::with_operation(
    term_five.clone(),
    vec![payload_one.clone()],
    PayloadType::String,
    MatchOperation::Eq,
  );
  TestPayloadCheckQuery::check_hits(
    &mut random,
    string_eq1.into(),
    &[25, 35, 45, 55, 65, 75, 85, 95],
  )?;

  // Both string comparisons return the same documents.
  let string_lt = SpanPayloadCheckQuery::with_operation(
    term_five.clone(),
    vec![payload_one.clone()],
    PayloadType::String,
    MatchOperation::Lt,
  );
  let string_lte = SpanPayloadCheckQuery::with_operation(
    term_five.clone(),
    vec![payload_zero.clone()],
    PayloadType::String,
    MatchOperation::Lte,
  );
  // String less than and string less than or equal to.
  let first_position_hits = [
    5, 500, 501, 502, 503, 504, 505, 506, 507, 508, 509, 510, 511, 512, 513, 514, 515, 516, 517,
    518, 519, 520, 521, 522, 523, 524, 525, 526, 527, 528, 529, 530, 531, 532, 533, 534, 535, 536,
    537, 538, 539, 540, 541, 542, 543, 544, 545, 546, 547, 548, 549, 550, 551, 552, 553, 554, 555,
    556, 557, 558, 559, 560, 561, 562, 563, 564, 565, 566, 567, 568, 569, 570, 571, 572, 573, 574,
    575, 576, 577, 578, 579, 580, 581, 582, 583, 584, 585, 586, 587, 588, 589, 590, 591, 592, 593,
    594, 595, 596, 597, 598, 599,
  ];
  TestPayloadCheckQuery::check_hits(&mut random, string_lt.into(), &first_position_hits)?;
  TestPayloadCheckQuery::check_hits(&mut random, string_lte.into(), &first_position_hits)?;

  // Greater than and greater than or equal to.
  let string_gt = SpanPayloadCheckQuery::with_operation(
    term_five.clone(),
    vec![payload_four],
    PayloadType::String,
    MatchOperation::Gt,
  );
  let string_gte = SpanPayloadCheckQuery::with_operation(
    term_five.clone(),
    vec![payload_five],
    PayloadType::String,
    MatchOperation::Gte,
  );
  let fifth_position_hits = [
    1125, 1135, 1145, 1155, 1165, 1175, 1185, 1195, 1225, 1235, 1245, 1255, 1265, 1275, 1285, 1295,
    1325, 1335, 1345, 1355, 1365, 1375, 1385, 1395, 1425, 1435, 1445, 1455, 1465, 1475, 1485, 1495,
    1525, 1535, 1545, 1555, 1565, 1575, 1585, 1595, 1625, 1635, 1645, 1655, 1665, 1675, 1685, 1695,
    1725, 1735, 1745, 1755, 1765, 1775, 1785, 1795, 1825, 1835, 1845, 1855, 1865, 1875, 1885, 1895,
    1925, 1935, 1945, 1955, 1965, 1975, 1985, 1995,
  ];
  TestPayloadCheckQuery::check_hits(&mut random, string_gt.into(), &fifth_position_hits)?;
  TestPayloadCheckQuery::check_hits(&mut random, string_gte.into(), &fifth_position_hits)?;

  // Check the case with more expected payloads than terms.
  let string_eq2_many = SpanPayloadCheckQuery::with_operation(
    term_five.clone(),
    vec![payload_one.clone(), payload_zero.clone()],
    PayloadType::String,
    MatchOperation::Eq,
  );
  // A span with fewer terms than expected payloads yields no hits. Returning an
  // error here would change the existing behavior.
  TestPayloadCheckQuery::check_hits(&mut random, string_eq2_many.into(), &[])?;

  // Two-term comparisons.
  let string_eq2 = SpanPayloadCheckQuery::with_operation(
    SpanNearQuery::new([term_fifty.clone(), term_five.clone()], 0, true)?.into(),
    vec![payload_zero.clone(), payload_one.clone()],
    PayloadType::String,
    MatchOperation::Eq,
  );
  TestPayloadCheckQuery::check_hits(&mut random, string_eq2.into(), &[55])?;

  let string_gt2 = SpanPayloadCheckQuery::with_operation(
    SpanNearQuery::new([term_fifty.clone(), term_five.clone()], 0, true)?.into(),
    vec![payload_zero.clone(), payload_one.clone()],
    PayloadType::String,
    MatchOperation::Gt,
  );
  TestPayloadCheckQuery::check_hits(
    &mut random,
    string_gt2.into(),
    &aligned_int_array(
      "     155,  255,  355,  455,  555,  655,  755,  855,  955,
       1055, 1155, 1255, 1355, 1455, 1555, 1655, 1755, 1855, 1955",
    ),
  )?;
  let string_gte2 = SpanPayloadCheckQuery::with_operation(
    SpanNearQuery::new([term_fifty.clone(), term_five.clone()], 0, true)?.into(),
    vec![payload_zero, payload_one],
    PayloadType::String,
    MatchOperation::Gte,
  );
  TestPayloadCheckQuery::check_hits(
    &mut random,
    string_gte2.into(),
    &aligned_int_array(
      "  55,  155,  255,  355,  455,  555,  655,  755,  855,  955,
       1055, 1155, 1255, 1355, 1455, 1555, 1655, 1755, 1855, 1955",
    ),
  )?;

  let string_lt2 = SpanPayloadCheckQuery::with_operation(
    SpanNearQuery::new([term_fifty.clone(), term_five.clone()], 0, true)?.into(),
    vec![payload_two.clone(), payload_three.clone()],
    PayloadType::String,
    MatchOperation::Lt,
  );
  TestPayloadCheckQuery::check_hits(&mut random, string_lt2.into(), &[55])?;
  let string_lte2 = SpanPayloadCheckQuery::with_operation(
    SpanNearQuery::new([term_fifty, term_five], 0, true)?.into(),
    vec![payload_two, payload_three],
    PayloadType::String,
    MatchOperation::Lte,
  );
  TestPayloadCheckQuery::check_hits(
    &mut random,
    string_lte2.into(),
    &[55, 155, 255, 355, 455, 555, 655, 755, 855, 955, 1055],
  )?;

  // Supporting SpanOrQuery would require handling reset() between its
  // subclauses, since reset brings the payload cursor back to zero.
  Ok(())
}

/// Parses comma-separated integers while ignoring surrounding whitespace.
/// This lets the source align values to show their relationships, such as
/// arranging `1, 2, 3` above `11, 12, 13`.
fn aligned_int_array(ints: &str) -> Vec<i32> {
  ints
    .split(',')
    .map(|part| part.trim().parse::<i32>().expect("expected a document ID"))
    .collect()
}

#[test]
fn test_unordered_payload_checks() -> Result<()> {
  let mut random = random();
  let term5 = SpanTermQuery::new(Term::from_text(FIELD, "five"));
  let term100 = SpanTermQuery::new(Term::from_text(FIELD, "hundred"));
  let term4 = SpanTermQuery::new(Term::from_text(FIELD, "four"));
  let near_query = SpanNearQuery::new([term5.into(), term100.into(), term4.into()], 0, false)?;

  let payloads = vec![
    Some(BytesRef::from_string("pos: 2")),
    Some(BytesRef::from_string("pos: 1")),
    Some(BytesRef::from_string("pos: 0")),
  ];
  let payload_query = SpanPayloadCheckQuery::new(near_query.clone().into(), payloads);
  TestPayloadCheckQuery::check_hits(&mut random, payload_query.into(), &[405])?;

  let payloads = vec![
    Some(BytesRef::from_string("pos: 0")),
    Some(BytesRef::from_string("pos: 1")),
    Some(BytesRef::from_string("pos: 2")),
  ];
  let payload_query = SpanPayloadCheckQuery::new(near_query.into(), payloads);
  TestPayloadCheckQuery::check_hits(&mut random, payload_query.into(), &[504])
}

#[test]
fn test_complex_span_checks() -> Result<()> {
  let mut random = random();
  let one = SpanTermQuery::new(Term::from_text(FIELD, "one"));
  let thous = SpanTermQuery::new(Term::from_text(FIELD, "thousand"));
  // There should be one position between 'thousand' and 'hundred'.
  let hundred = SpanTermQuery::new(Term::from_text(FIELD, "hundred"));
  let three = SpanTermQuery::new(Term::from_text(FIELD, "three"));

  let one_thous = SpanNearQuery::new([one.into(), thous.into()], 0, true)?;
  let hundred_three = SpanNearQuery::new([hundred.into(), three.into()], 0, true)?;
  let one_thous_hun_three = SpanNearQuery::new([one_thous.into(), hundred_three.into()], 1, true)?;

  // This range is too small.
  let query = SpanPositionRangeQuery::new(one_thous_hun_three.clone().into(), 1, 2);
  TestPayloadCheckQuery::check_hits(&mut random, query.into(), &[])?;
  // This range includes the spans.
  let query = SpanPositionRangeQuery::new(one_thous_hun_three.clone().into(), 0, 6);
  TestPayloadCheckQuery::check_hits(
    &mut random,
    query.into(),
    &[1103, 1203, 1303, 1403, 1503, 1603, 1703, 1803, 1903],
  )?;

  let payloads = vec![
    Some(BytesRef::from_string("pos: 0")),
    Some(BytesRef::from_string("pos: 1")),
    Some(BytesRef::from_string("pos: 3")),
    Some(BytesRef::from_string("pos: 4")),
  ];
  let query = SpanPayloadCheckQuery::new(one_thous_hun_three.into(), payloads);
  TestPayloadCheckQuery::check_hits(
    &mut random,
    query.into(),
    &[1103, 1203, 1303, 1403, 1503, 1603, 1703, 1803, 1903],
  )
}

#[test]
fn test_equality() {
  LazyLock::force(&SEARCHER);
  let sq1: SpanQueryEnum = SpanTermQuery::new(Term::from_text(FIELD, "one")).into();
  let sq2: SpanQueryEnum = SpanTermQuery::new(Term::from_text(FIELD, "two")).into();
  let payload1 = Some(BytesRef::from_string("pay1"));
  let payload2 = Some(BytesRef::from_string("pay2"));
  let query1 = SpanPayloadCheckQuery::new(sq1.clone(), vec![payload1.clone()]);
  let query2 = SpanPayloadCheckQuery::new(sq2.clone(), vec![payload1.clone()]);
  let query3 = SpanPayloadCheckQuery::new(sq1.clone(), vec![payload2.clone()]);
  let query4 = SpanPayloadCheckQuery::new(sq2, vec![payload2]);
  let query5 = SpanPayloadCheckQuery::new(sq1.clone(), vec![payload1]);

  assert_eq!(query1, query5);
  assert_ne!(query1, query2);
  assert_ne!(query1, query3);
  assert_ne!(query1, query4);
  assert_ne!(query2, query3);
  assert_ne!(query2, query4);
  assert_ne!(query3, query4);

  // Create an integer and a float encoded payload.
  let int_payload = Some(BytesRef::from_bytes(451_i32.to_be_bytes().to_vec()));
  // These are the IEEE 754 bits of the Java literal `2.71828f`.
  let float_payload = Some(BytesRef::from_bytes(0x402d_f84d_u32.to_be_bytes().to_vec()));
  let float_lt_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![float_payload.clone()],
    PayloadType::Float,
    MatchOperation::Lt,
  );
  let float_lte_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![float_payload.clone()],
    PayloadType::Float,
    MatchOperation::Lte,
  );
  let float_gt_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![float_payload.clone()],
    PayloadType::Float,
    MatchOperation::Gt,
  );
  let float_gte_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![float_payload],
    PayloadType::Float,
    MatchOperation::Gte,
  );

  let int_lt_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::Int,
    MatchOperation::Lt,
  );
  let int_lte_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::Int,
    MatchOperation::Lte,
  );
  let int_gt_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::Int,
    MatchOperation::Gt,
  );
  let int_gte_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::Int,
    MatchOperation::Gt,
  );

  // String inequality checks.
  let string_lt_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::String,
    MatchOperation::Lt,
  );
  let string_lte_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::String,
    MatchOperation::Lte,
  );
  let string_gt_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::String,
    MatchOperation::Gt,
  );
  let string_gte_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::String,
    MatchOperation::Gt,
  );
  let string_eq_query = SpanPayloadCheckQuery::with_operation(
    sq1.clone(),
    vec![int_payload.clone()],
    PayloadType::String,
    MatchOperation::Eq,
  );

  let string_default_query = SpanPayloadCheckQuery::new(sq1, vec![int_payload]);

  assert_eq!(string_default_query, string_eq_query);
  assert_ne!(string_default_query, string_gt_query);
  assert_ne!(string_default_query, string_gte_query);
  assert_ne!(string_default_query, string_lt_query);
  assert_ne!(string_default_query, string_lte_query);

  assert_ne!(float_lt_query, float_lte_query);
  assert_ne!(float_lt_query, float_gt_query);
  assert_ne!(float_lt_query, float_gte_query);
  assert_ne!(float_lt_query, int_lt_query);
  assert_ne!(float_lt_query, int_lte_query);
  assert_ne!(float_lt_query, int_gt_query);
  assert_ne!(float_lt_query, int_gte_query);
}

#[test]
fn test_rewrite() -> Result<()> {
  let mut random = random();
  let fiv = SpanMultiTermQueryWrapper::new(WildcardQuery::new(Term::from_text(FIELD, "fiv*"))?);
  let hund = SpanMultiTermQueryWrapper::new(WildcardQuery::new(Term::from_text(FIELD, "hund*"))?);
  let twent = SpanMultiTermQueryWrapper::new(WildcardQuery::new(Term::from_text(FIELD, "twent*"))?);
  let nin = SpanMultiTermQueryWrapper::new(WildcardQuery::new(Term::from_text(FIELD, "nin*"))?);

  let sq = SpanNearQuery::new([fiv.into(), hund.into(), twent.into(), nin.into()], 0, true)?;

  let payloads = vec![
    Some(BytesRef::from_string("pos: 0")),
    Some(BytesRef::from_string("pos: 1")),
    Some(BytesRef::from_string("pos: 2")),
    Some(BytesRef::from_string("pos: 3")),
  ];
  let query = SpanPayloadCheckQuery::new(sq.into(), payloads);

  // Without a successful rewrite this search would fail with "Rewrite first!".
  TestPayloadCheckQuery::check_hits(&mut random, query.into(), &[529])
}
