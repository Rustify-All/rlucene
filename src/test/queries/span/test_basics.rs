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
  span_first_query, span_near_ordered_query, span_near_ordered_query_with_clauses,
  span_near_unordered_query, span_not_query, span_not_query_with_pre_post, span_or_query,
  span_or_query_with_clauses, span_position_range_query, span_term_query,
};
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::text_field::TextField;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::disjunction_max_query::DisjunctionMaxQuery;
use crate::core::search::phrase_query::PhraseQuery;
use crate::core::search::query::Query;
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_score_doc_collector_manager::TopScoreDocCollectorManager;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::english::English;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  new_searcher_with_reader, new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::Rng;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

/// Tests basic search capabilities.
///
/// Each of 2,000 documents contains its number written in English. For example,
/// document 333 contains "three hundred thirty-three", which the analyzer
/// splits into `three hundred thirty three`.
///
/// Each query's complete hit set is compared with the expected document IDs
/// to test indexing and searching together.
#[allow(dead_code)]
pub struct TestBasics;

static CONTEXT: LazyLock<DefaultIndexSearchCR> = LazyLock::new(|| {
  let mut random = random();
  TestBasics::set_up(&mut random).expect("failed to initialize TestBasics")
});

impl TestBasics {
  fn set_up<R>(random: &mut R) -> Result<DefaultIndexSearchCR>
  where
    R: Rng,
  {
    let dir = new_directory_shared(random)?;
    let a = MockAnalyzer::with_automaton(random, mock_tokenizer::SIMPLE.clone(), true);
    let mut iwc = new_index_writer_config_with_analyzer(random, a)?;
    iwc.set_max_buffered_docs(TestUtil::next_int(random, 100, 1000));
    iwc.set_merge_policy(new_log_merge_policy(random)?);
    let writer = RandomIndexWriter::with_config(random, dir, iwc);
    // Keep optional writer diagnostics to standard output disabled here.
    let mut field_to_type = HashMap::new();
    for i in 0..2000 {
      let mut doc = Document::new();
      let field = new_text_field(
        random,
        "field",
        English::int_to_english(i),
        Store::Yes,
        &mut field_to_type,
      )?;
      doc.add(field);
      writer.add_document(random, doc)?;
    }
    let reader = writer.get_reader(random)?;
    let searcher = new_searcher_with_reader(reader)?;
    writer.close(random)?;
    Ok(searcher)
  }

  fn check_hits<R>(
    random: &mut R,
    query: Query,
    searcher: &DefaultIndexSearchCR,
    results: &[i32],
  ) -> Result<()>
  where
    R: Rng,
  {
    CheckHits::check_hits(random, query, "field", searcher, results)
  }
}

#[test]
fn test_term() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = TermQuery::new(Term::from_text("field", "seventy"));
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179,
      270, 271, 272, 273, 274, 275, 276, 277, 278, 279, 370, 371, 372, 373, 374, 375, 376, 377,
      378, 379, 470, 471, 472, 473, 474, 475, 476, 477, 478, 479, 570, 571, 572, 573, 574, 575,
      576, 577, 578, 579, 670, 671, 672, 673, 674, 675, 676, 677, 678, 679, 770, 771, 772, 773,
      774, 775, 776, 777, 778, 779, 870, 871, 872, 873, 874, 875, 876, 877, 878, 879, 970, 971,
      972, 973, 974, 975, 976, 977, 978, 979, 1070, 1071, 1072, 1073, 1074, 1075, 1076, 1077, 1078,
      1079, 1170, 1171, 1172, 1173, 1174, 1175, 1176, 1177, 1178, 1179, 1270, 1271, 1272, 1273,
      1274, 1275, 1276, 1277, 1278, 1279, 1370, 1371, 1372, 1373, 1374, 1375, 1376, 1377, 1378,
      1379, 1470, 1471, 1472, 1473, 1474, 1475, 1476, 1477, 1478, 1479, 1570, 1571, 1572, 1573,
      1574, 1575, 1576, 1577, 1578, 1579, 1670, 1671, 1672, 1673, 1674, 1675, 1676, 1677, 1678,
      1679, 1770, 1771, 1772, 1773, 1774, 1775, 1776, 1777, 1778, 1779, 1870, 1871, 1872, 1873,
      1874, 1875, 1876, 1877, 1878, 1879, 1970, 1971, 1972, 1973, 1974, 1975, 1976, 1977, 1978,
      1979,
    ],
  )
}

#[test]
fn test_term2() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = TermQuery::new(Term::from_text("field", "seventish"));
  TestBasics::check_hits(&mut random, query.into(), searcher, &[])
}

#[test]
fn test_phrase() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = PhraseQuery::from_terms_no_slop("field", ["seventy", "seven"])?;
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      77, 177, 277, 377, 477, 577, 677, 777, 877, 977, 1077, 1177, 1277, 1377, 1477, 1577, 1677,
      1777, 1877, 1977,
    ],
  )
}

#[test]
fn test_phrase2() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = PhraseQuery::from_terms_no_slop("field", ["seventish", "seven"])?;
  TestBasics::check_hits(&mut random, query.into(), searcher, &[])
}

#[test]
fn test_boolean() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let mut bq = BooleanQueryBuilder::new();
  bq.add(
    TermQuery::new(Term::from_text("field", "seventy")),
    Occur::Must,
  )?;
  bq.add(
    TermQuery::new(Term::from_text("field", "seven")),
    Occur::Must,
  )?;
  let query = bq.build();
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      77, 177, 277, 377, 477, 577, 677, 770, 771, 772, 773, 774, 775, 776, 777, 778, 779, 877, 977,
      1077, 1177, 1277, 1377, 1477, 1577, 1677, 1770, 1771, 1772, 1773, 1774, 1775, 1776, 1777,
      1778, 1779, 1877, 1977,
    ],
  )
}

#[test]
fn test_boolean2() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let mut bq = BooleanQueryBuilder::new();
  bq.add(
    TermQuery::new(Term::from_text("field", "sevento")),
    Occur::Must,
  )?;
  bq.add(
    TermQuery::new(Term::from_text("field", "sevenly")),
    Occur::Must,
  )?;
  let query = bq.build();
  TestBasics::check_hits(&mut random, query.into(), searcher, &[])
}

#[test]
fn test_span_near_exact() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = span_near_ordered_query("field", 0, &["seventy", "seven"])?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      77, 177, 277, 377, 477, 577, 677, 777, 877, 977, 1077, 1177, 1277, 1377, 1477, 1577, 1677,
      1777, 1877, 1977,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[77, 977])
}

#[test]
fn test_span_term_query() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = span_term_query("field", "seventy");
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 170, 171, 172, 173, 174, 175, 176, 177, 178, 179,
      270, 271, 272, 273, 274, 275, 276, 277, 278, 279, 370, 371, 372, 373, 374, 375, 376, 377,
      378, 379, 470, 471, 472, 473, 474, 475, 476, 477, 478, 479, 570, 571, 572, 573, 574, 575,
      576, 577, 578, 579, 670, 671, 672, 673, 674, 675, 676, 677, 678, 679, 770, 771, 772, 773,
      774, 775, 776, 777, 778, 779, 870, 871, 872, 873, 874, 875, 876, 877, 878, 879, 970, 971,
      972, 973, 974, 975, 976, 977, 978, 979, 1070, 1071, 1072, 1073, 1074, 1075, 1076, 1077, 1078,
      1079, 1170, 1270, 1370, 1470, 1570, 1670, 1770, 1870, 1970, 1171, 1172, 1173, 1174, 1175,
      1176, 1177, 1178, 1179, 1271, 1272, 1273, 1274, 1275, 1276, 1277, 1278, 1279, 1371, 1372,
      1373, 1374, 1375, 1376, 1377, 1378, 1379, 1471, 1472, 1473, 1474, 1475, 1476, 1477, 1478,
      1479, 1571, 1572, 1573, 1574, 1575, 1576, 1577, 1578, 1579, 1671, 1672, 1673, 1674, 1675,
      1676, 1677, 1678, 1679, 1771, 1772, 1773, 1774, 1775, 1776, 1777, 1778, 1779, 1871, 1872,
      1873, 1874, 1875, 1876, 1877, 1878, 1879, 1971, 1972, 1973, 1974, 1975, 1976, 1977, 1978,
      1979,
    ],
  )
}

#[test]
fn test_span_near_unordered() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = span_near_unordered_query("field", 4, &["nine", "six"])?;
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      609, 629, 639, 649, 659, 669, 679, 689, 699, 906, 926, 936, 946, 956, 966, 976, 986, 996,
      1609, 1629, 1639, 1649, 1659, 1669, 1679, 1689, 1699, 1906, 1926, 1936, 1946, 1956, 1966,
      1976, 1986, 1996,
    ],
  )
}

#[test]
fn test_span_near_ordered() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = span_near_ordered_query("field", 4, &["nine", "six"])?;
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      906, 926, 936, 946, 956, 966, 976, 986, 996, 1906, 1926, 1936, 1946, 1956, 1966, 1976, 1986,
      1996,
    ],
  )
}

fn assert_positive_explanations(
  searcher: &DefaultIndexSearchCR,
  query: &SpanQueryEnum,
  docs: &[i32],
) -> Result<()> {
  for &doc in docs {
    let explanation = searcher.explain(query.clone(), doc)?;
    assert!(
      explanation
        .get_value()
        .to_f64()
        .expect("expected numeric score")
        > 0.0,
      "Scorer explanation for doc {doc} must have a positive score: {explanation}",
    );
  }
  Ok(())
}

#[test]
fn test_span_not() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near = span_near_ordered_query("field", 4, &["eight", "one"])?;
  let query = span_not_query(near, span_term_query("field", "forty"))?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      801, 821, 831, 851, 861, 871, 881, 891, 1801, 1821, 1831, 1851, 1861, 1871, 1881, 1891,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[801, 891])
}

#[test]
fn test_span_not_no_overflow_on_large_spans() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near = span_near_ordered_query("field", 4, &["eight", "one"])?;
  let query =
    span_not_query_with_pre_post(near, span_term_query("field", "forty"), i32::MAX, i32::MAX)?;
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      801, 821, 831, 851, 861, 871, 881, 891, 1801, 1821, 1831, 1851, 1861, 1871, 1881, 1891,
    ],
  )
}

#[test]
fn test_span_with_multiple_not_single() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near = span_near_ordered_query("field", 4, &["eight", "one"])?;
  let or = span_or_query("field", &["forty"])?;
  let query = span_not_query(near, or)?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      801, 821, 831, 851, 861, 871, 881, 891, 1801, 1821, 1831, 1851, 1861, 1871, 1881, 1891,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[801, 891])
}

#[test]
fn test_span_with_multiple_not_many() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near = span_near_ordered_query("field", 4, &["eight", "one"])?;
  let or = span_or_query("field", &["forty", "sixty", "eighty"])?;
  let query = span_not_query(near, or)?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      801, 821, 831, 851, 871, 891, 1801, 1821, 1831, 1851, 1871, 1891,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[801, 891])
}

#[test]
fn test_npe_in_span_near_with_span_not() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near = span_near_ordered_query("field", 4, &["eight", "one"])?;
  let exclude = span_near_ordered_query("field", 1, &["hundred", "forty"])?;
  let query = span_not_query(near, exclude)?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      801, 821, 831, 851, 861, 871, 881, 891, 1801, 1821, 1831, 1851, 1861, 1871, 1881, 1891,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[801, 891])
}

#[test]
fn test_npe_in_span_near_in_span_first_in_span_not() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let n = 5;
  let include = span_first_query(span_term_query("field", "forty"), n);
  let near = span_near_ordered_query("field", n - 1, &["hundred", "forty"])?;
  let exclude = span_first_query(near, n - 1);
  let query = span_not_query(include, exclude)?;

  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 1040, 1041, 1042, 1043, 1044, 1045, 1046, 1047, 1048,
      1049, 1140, 1141, 1142, 1143, 1144, 1145, 1146, 1147, 1148, 1149, 1240, 1241, 1242, 1243,
      1244, 1245, 1246, 1247, 1248, 1249, 1340, 1341, 1342, 1343, 1344, 1345, 1346, 1347, 1348,
      1349, 1440, 1441, 1442, 1443, 1444, 1445, 1446, 1447, 1448, 1449, 1540, 1541, 1542, 1543,
      1544, 1545, 1546, 1547, 1548, 1549, 1640, 1641, 1642, 1643, 1644, 1645, 1646, 1647, 1648,
      1649, 1740, 1741, 1742, 1743, 1744, 1745, 1746, 1747, 1748, 1749, 1840, 1841, 1842, 1843,
      1844, 1845, 1846, 1847, 1848, 1849, 1940, 1941, 1942, 1943, 1944, 1945, 1946, 1947, 1948,
      1949,
    ],
  )
}

#[test]
fn test_span_not_window_one() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near = span_near_ordered_query("field", 4, &["eight", "forty"])?;
  let query = span_not_query_with_pre_post(near, span_term_query("field", "one"), 1, 1)?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      840, 842, 843, 844, 845, 846, 847, 848, 849, 1840, 1842, 1843, 1844, 1845, 1846, 1847, 1848,
      1849,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[840, 1842])
}

#[test]
fn test_span_not_window_two_before() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near = span_near_ordered_query("field", 4, &["eight", "forty"])?;
  let query = span_not_query_with_pre_post(near, span_term_query("field", "one"), 2, 0)?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[840, 841, 842, 843, 844, 845, 846, 847, 848, 849],
  )?;
  assert_positive_explanations(searcher, &query, &[840, 849])
}

#[test]
fn test_span_not_window_neg_post() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  // Test handling of an exclusion window below zero.
  let near = span_near_ordered_query("field", 4, &["eight", "one"])?;
  let or = span_or_query("field", &["forty"])?;
  let query = span_not_query_with_pre_post(near.clone(), or.clone(), 0, -1)?;
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      801, 821, 831, 851, 861, 871, 881, 891, 1801, 1821, 1831, 1851, 1861, 1871, 1881, 1891,
    ],
  )?;

  let query = span_not_query_with_pre_post(near, or, 0, -2)?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      801, 821, 831, 841, 851, 861, 871, 881, 891, 1801, 1821, 1831, 1841, 1851, 1861, 1871, 1881,
      1891,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[801, 891])
}

#[test]
fn test_span_not_window_neg_pre() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  // Test handling of an exclusion window below zero.
  let near = span_near_ordered_query("field", 4, &["eight", "one"])?;
  let or = span_or_query("field", &["forty"])?;
  let query = span_not_query_with_pre_post(near.clone(), or.clone(), -2, 0)?;
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      801, 821, 831, 851, 861, 871, 881, 891, 1801, 1821, 1831, 1851, 1861, 1871, 1881, 1891,
    ],
  )?;

  let query = span_not_query_with_pre_post(near, or, -3, 0)?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      801, 821, 831, 841, 851, 861, 871, 881, 891, 1801, 1821, 1831, 1841, 1851, 1861, 1871, 1881,
      1891,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[801, 891])
}

#[test]
fn test_span_not_window_double_excludes_before() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  // Exclude "one hundred forty two" because "one" occurs two positions before "forty two".
  let near = span_near_ordered_query("field", 2, &["forty", "two"])?;
  let exclude = span_term_query("field", "one");
  let query = span_not_query_with_pre_post(near, exclude, 4, 1)?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[42, 242, 342, 442, 542, 642, 742, 842, 942],
  )?;
  assert_positive_explanations(searcher, &query, &[242, 942])
}

#[test]
fn test_span_first() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let query = span_first_query(span_term_query("field", "five"), 1);

  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      5, 500, 501, 502, 503, 504, 505, 506, 507, 508, 509, 510, 511, 512, 513, 514, 515, 516, 517,
      518, 519, 520, 521, 522, 523, 524, 525, 526, 527, 528, 529, 530, 531, 532, 533, 534, 535,
      536, 537, 538, 539, 540, 541, 542, 543, 544, 545, 546, 547, 548, 549, 550, 551, 552, 553,
      554, 555, 556, 557, 558, 559, 560, 561, 562, 563, 564, 565, 566, 567, 568, 569, 570, 571,
      572, 573, 574, 575, 576, 577, 578, 579, 580, 581, 582, 583, 584, 585, 586, 587, 588, 589,
      590, 591, 592, 593, 594, 595, 596, 597, 598, 599,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[5, 599])
}

#[test]
fn test_span_position_range() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let term1 = span_term_query("field", "five");
  let mut query = span_position_range_query(term1.clone(), 1, 2);

  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[25, 35, 45, 55, 65, 75, 85, 95],
  )?;
  assert_positive_explanations(searcher, &query, &[25, 95])?;

  query = span_position_range_query(term1.clone(), 0, 1);
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      5, 500, 501, 502, 503, 504, 505, 506, 507, 508, 509, 510, 511, 512, 513, 514, 515, 516, 517,
      518, 519, 520, 521, 522, 523, 524, 525, 526, 527, 528, 529, 530, 531, 532, 533, 534, 535,
      536, 537, 538, 539, 540, 541, 542, 543, 544, 545, 546, 547, 548, 549, 550, 551, 552, 553,
      554, 555, 556, 557, 558, 559, 560, 561, 562, 563, 564, 565, 566, 567, 568, 569, 570, 571,
      572, 573, 574, 575, 576, 577, 578, 579, 580, 581, 582, 583, 584, 585, 586, 587, 588, 589,
      590, 591, 592, 593, 594, 595, 596, 597, 598, 599,
    ],
  )?;

  query = span_position_range_query(term1, 6, 7);
  TestBasics::check_hits(&mut random, query.into(), searcher, &[])
}

#[test]
fn test_span_or() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near1 = span_near_ordered_query("field", 0, &["thirty", "three"])?;
  let near2 = span_near_ordered_query("field", 0, &["forty", "seven"])?;
  let query = span_or_query_with_clauses([near1, near2])?;
  TestBasics::check_hits(
    &mut random,
    query.clone().into(),
    searcher,
    &[
      33, 47, 133, 147, 233, 247, 333, 347, 433, 447, 533, 547, 633, 647, 733, 747, 833, 847, 933,
      947, 1033, 1047, 1133, 1147, 1233, 1247, 1333, 1347, 1433, 1447, 1533, 1547, 1633, 1647,
      1733, 1747, 1833, 1847, 1933, 1947,
    ],
  )?;
  assert_positive_explanations(searcher, &query, &[33, 947])
}

#[test]
fn test_span_exact_nested() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let near1 = span_near_ordered_query("field", 0, &["three", "hundred"])?;
  let near2 = span_near_ordered_query("field", 0, &["thirty", "three"])?;
  let query = span_near_ordered_query_with_clauses(0, [near1, near2])?;
  TestBasics::check_hits(&mut random, query.clone().into(), searcher, &[333, 1333])?;
  assert_positive_explanations(searcher, &query, &[333])
}

#[test]
fn test_span_near_or() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let to1 = span_or_query("field", &["six", "seven"])?;
  let to2 = span_or_query("field", &["seven", "six"])?;
  let query = span_near_ordered_query_with_clauses(10, [to1, to2])?;
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      606, 607, 626, 627, 636, 637, 646, 647, 656, 657, 666, 667, 676, 677, 686, 687, 696, 697,
      706, 707, 726, 727, 736, 737, 746, 747, 756, 757, 766, 767, 776, 777, 786, 787, 796, 797,
      1606, 1607, 1626, 1627, 1636, 1637, 1646, 1647, 1656, 1657, 1666, 1667, 1676, 1677, 1686,
      1687, 1696, 1697, 1706, 1707, 1726, 1727, 1736, 1737, 1746, 1747, 1756, 1757, 1766, 1767,
      1776, 1777, 1786, 1787, 1796, 1797,
    ],
  )
}

#[test]
fn test_span_complex1() -> Result<()> {
  let mut random = random();
  let searcher = &*CONTEXT;
  let tt1 = span_near_ordered_query("field", 0, &["six", "hundred"])?;
  let tt2 = span_near_ordered_query("field", 0, &["seven", "hundred"])?;
  let to1 = span_or_query_with_clauses([tt1, tt2])?;
  let to2 = span_or_query("field", &["seven", "six"])?;
  let query = span_near_ordered_query_with_clauses(100, [to1, to2])?;
  TestBasics::check_hits(
    &mut random,
    query.into(),
    searcher,
    &[
      606, 607, 626, 627, 636, 637, 646, 647, 656, 657, 666, 667, 676, 677, 686, 687, 696, 697,
      706, 707, 726, 727, 736, 737, 746, 747, 756, 757, 766, 767, 776, 777, 786, 787, 796, 797,
      1606, 1607, 1626, 1627, 1636, 1637, 1646, 1647, 1656, 1657, 1666, 1667, 1676, 1677, 1686,
      1687, 1696, 1697, 1706, 1707, 1726, 1727, 1736, 1737, 1746, 1747, 1756, 1757, 1766, 1767,
      1776, 1777, 1786, 1787, 1796, 1797,
    ],
  )
}

// LUCENE-4477 / LUCENE-4401:
#[test]
fn test_boolean_span_query() -> Result<()> {
  let failed = false;
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let config = IndexWriterConfig::with_analyzer(analyzer)?;
  let writer = IndexWriter::new(directory.clone(), config)?;
  let field = "content";
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    field,
    "clockwork orange",
    Store::Yes,
  )?);
  writer.add_document(doc)?;
  writer.close()?;

  let reader = Arc::new(directory_reader::open(directory.clone())?);
  let searcher = new_searcher(&mut random, reader.clone())?;

  let mut query = BooleanQueryBuilder::new();
  let sq1 = SpanTermQuery::new(Term::from_text(field, "clockwork"));
  let sq2 = SpanTermQuery::new(Term::from_text(field, "clckwork"));
  query.add(sq1, Occur::Should)?;
  query.add(sq2, Occur::Should)?;
  let collector_manager = TopScoreDocCollectorManager::new(1000, i32::MAX as usize)?;
  let top_docs = searcher.search_with_collector_manager(query.build(), &collector_manager)?;
  let hits = top_docs.score_docs.len();
  for score_doc in top_docs.score_docs {
    println!("{}", score_doc.doc);
  }
  reader.close()?;
  assert!(!failed, "Bug in boolean query composed of span queries");
  assert_eq!(1, hits, "Bug in boolean query composed of span queries");
  directory.close()
}

// LUCENE-4477 / LUCENE-4401:
#[test]
fn test_dismax_span_query() -> Result<()> {
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::new(&mut random);
  let config = IndexWriterConfig::with_analyzer(analyzer)?;
  let writer = IndexWriter::new(directory.clone(), config)?;
  let field = "content";
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    field,
    "clockwork orange",
    Store::Yes,
  )?);
  writer.add_document(doc)?;
  writer.close()?;

  let reader = Arc::new(directory_reader::open(directory.clone())?);
  let searcher = new_searcher(&mut random, reader.clone())?;

  let query = DisjunctionMaxQuery::new(
    [
      SpanTermQuery::new(Term::from_text(field, "clockwork")).into(),
      SpanTermQuery::new(Term::from_text(field, "clckwork")).into(),
    ],
    1.0,
  )?;
  let collector_manager = TopScoreDocCollectorManager::new(1000, i32::MAX as usize)?;
  let top_docs = searcher.search_with_collector_manager(query, &collector_manager)?;
  let hits = top_docs.score_docs.len();
  for score_doc in top_docs.score_docs {
    println!("{}", score_doc.doc);
  }
  reader.close()?;
  assert_eq!(1, hits);
  directory.close()
}
