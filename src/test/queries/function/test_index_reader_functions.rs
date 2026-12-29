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
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::document::text_field::TextField;
use crate::core::index::BytesRef;
use crate::core::index::term::Term;
use crate::core::search::double_values_source::DoubleValuesSourceEnum;
use crate::core::search::field_value_hit_queue::TopFieldScoreDoc;
use crate::core::search::long_values_source::LongValuesSource;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::query::Query;
use crate::core::search::score_doc::{ScoreDoc, ScoreDocLike};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::top_docs::TopDocsLike;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_score_query::FunctionScoreQuery;
use crate::queries::function::index_reader_functions::IndexReaderFunctions;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  random,
};
use rand::RngExt;
use std::sync::LazyLock;

struct TestIndexReaderFunctions;

static SEARCHER: LazyLock<DefaultIndexSearchCR> = LazyLock::new(|| {
  TestIndexReaderFunctions::before_class().expect("create the IndexReaderFunctions test index")
});

const DOCUMENTS: [[&str; 13]; 2] = [
  // id, double, float, int, long, string, text, double MV (x3), int MV (x3).
  // This index uses just the id, string and text columns.
  [
    "0",
    "3.63",
    "5.2",
    "35",
    "4343",
    "test",
    "this is a test test test",
    "2.13",
    "3.69",
    "-0.11",
    "1",
    "7",
    "5",
  ],
  [
    "1",
    "5.65",
    "9.3",
    "54",
    "1954",
    "bar",
    "second test",
    "12.79",
    "123.456",
    "0.01",
    "12",
    "900",
    "-1",
  ],
];

impl TestIndexReaderFunctions {
  fn before_class() -> Result<DefaultIndexSearchCR> {
    let mut random = random();
    let dir = new_directory_shared(&mut random)?;
    let analyzer = MockAnalyzer::new(&mut random);
    let mut iw_config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    iw_config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let iw = RandomIndexWriter::with_config(&mut random, dir, iw_config);
    for doc in DOCUMENTS {
      let mut document = Document::new();
      document.add(StringField::from_string("id", doc[0], Store::No)?);
      document.add(SortedDocValuesField::new(
        "id",
        BytesRef::from_string(doc[0]),
      ));
      document.add(StringField::from_string("string", doc[5], Store::No)?);
      document.add(SortedDocValuesField::new(
        "string",
        BytesRef::from_string(doc[5]),
      ));
      document.add(TextField::from_string("text", doc[6], Store::No)?);
      iw.add_document(&mut random, document)?;
    }

    let reader = iw.get_reader(&mut random)?;
    let searcher = new_searcher(&mut random, reader)?;
    iw.close(&mut random)?;
    Ok(searcher)
  }
}

#[test]
fn test_doc_freq() -> Result<()> {
  let vs: DoubleValuesSourceEnum =
    IndexReaderFunctions::doc_freq(Term::from_text("text", "test")).into();
  assert_hits(&vs, [2.0, 2.0])?;
  assert_eq!("docFreq(text:test)", vs.to_string());
  assert_cacheable(vs, false)
}

#[test]
fn test_max_doc() -> Result<()> {
  let vs: DoubleValuesSourceEnum = IndexReaderFunctions::max_doc().into();
  assert_hits(&vs, [2.0, 2.0])?;
  assert_eq!("maxDoc()", vs.to_string());
  assert_cacheable(vs, false)
}

#[test]
fn test_num_docs() -> Result<()> {
  let vs: DoubleValuesSourceEnum = IndexReaderFunctions::num_docs().into();
  assert_hits(&vs, [2.0, 2.0])?;
  assert_eq!("numDocs()", vs.to_string());
  assert_cacheable(vs, false)
}

#[test]
fn test_sum_total_term_freq() -> Result<()> {
  let vs = IndexReaderFunctions::sum_total_term_freq("text");
  assert_hits(&vs.to_double_values_source().into(), [8.0, 8.0])?;
  assert_eq!("sumTotalTermFreq(text)", vs.to_string());
  assert_cacheable(vs.to_double_values_source().into(), false)
}

#[test]
fn test_term_freq() -> Result<()> {
  assert_hits(
    &IndexReaderFunctions::term_freq(Term::from_text("string", "bar")).into(),
    [0.0, 1.0],
  )?;
  assert_hits(
    &IndexReaderFunctions::term_freq(Term::from_text("text", "test")).into(),
    [3.0, 1.0],
  )?;
  assert_hits(
    &IndexReaderFunctions::term_freq(Term::from_text("bogus", "bogus")).into(),
    [0.0, 0.0],
  )?;
  assert_eq!(
    "termFreq(string:bar)",
    IndexReaderFunctions::term_freq(Term::from_text("string", "bar")).to_string()
  );
  assert_cacheable(
    IndexReaderFunctions::term_freq(Term::from_text("text", "test")).into(),
    true,
  )
}

#[test]
fn test_total_term_freq() -> Result<()> {
  let vs: DoubleValuesSourceEnum =
    IndexReaderFunctions::total_term_freq(Term::from_text("text", "test")).into();
  assert_hits(&vs, [4.0, 4.0])?;
  assert_eq!("totalTermFreq(text:test)", vs.to_string());
  assert_cacheable(vs, false)
}

#[test]
fn test_num_deleted_docs() -> Result<()> {
  let vs: DoubleValuesSourceEnum = IndexReaderFunctions::num_deleted_docs().into();
  assert_hits(&vs, [0.0, 0.0])?;
  assert_eq!("numDeletedDocs()", vs.to_string());
  assert_cacheable(vs, false)
}

#[test]
fn test_sum_doc_freq() -> Result<()> {
  let vs: DoubleValuesSourceEnum = IndexReaderFunctions::sum_doc_freq("text").into();
  assert_hits(&vs, [6.0, 6.0])?;
  assert_eq!("sumDocFreq(text)", vs.to_string());
  assert_cacheable(vs, false)
}

#[test]
fn test_doc_count() -> Result<()> {
  let vs: DoubleValuesSourceEnum = IndexReaderFunctions::doc_count("text").into();
  assert_hits(&vs, [2.0, 2.0])?;
  assert_eq!("docCount(text)", vs.to_string());
  assert_cacheable(vs, false)
}

fn assert_cacheable(vs: DoubleValuesSourceEnum, expected: bool) -> Result<()> {
  let q = FunctionScoreQuery::new(MatchAllDocsQuery::new().into(), vs);
  let w = SEARCHER.create_weight(q, ScoreMode::Complete, 1.0)?;
  let ctx = &SEARCHER.get_leaf_contexts()?[0];
  assert_eq!(expected, w.is_cacheable(ctx)?);
  Ok(())
}

fn assert_hits(vs: &DoubleValuesSourceEnum, scores: [f32; 2]) -> Result<()> {
  let q: Query = FunctionScoreQuery::new(MatchAllDocsQuery::new().into(), vs.clone()).into();
  let mut expected = Vec::with_capacity(scores.len());
  let mut expected_docs = Vec::with_capacity(scores.len());
  for (i, score) in scores.into_iter().enumerate() {
    expected_docs.push(i as i32);
    expected.push(TopFieldScoreDoc::Score(ScoreDoc::new(i as i32, score)));
  }
  let docs = SEARCHER.search_with_sort_score(
    q.clone(),
    DOCUMENTS.len(),
    Sort::with_fields([SortField::new(Some("id"), SortFieldType::String)?])?,
    true,
  )?;
  CheckHits::check_hits(&mut random(), q.clone(), "", &SEARCHER, &expected_docs)?;
  CheckHits::check_hits_query(&q, &expected, docs.score_docs(), &expected_docs)?;
  CheckHits::check_explanations(&q, "", &SEARCHER)?;
  assert_sort(vs, &mut expected)
}

fn assert_sort(vs: &DoubleValuesSourceEnum, expected: &mut [TopFieldScoreDoc]) -> Result<()> {
  let reversed = random().random();
  expected.sort_by(|a, b| {
    let diff = if reversed {
      b.score() - a.score()
    } else {
      a.score() - b.score()
    };
    (diff as i32).cmp(&0)
  });
  let expected_docs: Vec<i32> = expected.iter().map(TopFieldScoreDoc::doc).collect();
  let docs = SEARCHER.search_with_sort(
    MatchAllDocsQuery::new(),
    expected.len(),
    Sort::with_fields([vs.get_sort_field(reversed)?])?,
  )?;
  CheckHits::check_hits_query(
    &MatchAllDocsQuery::new().into(),
    expected,
    docs.score_docs(),
    &expected_docs,
  )
}
