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
use crate::core::document::text_field::TextField;
use crate::core::index::index_reader::IndexReader;
use crate::core::search::field_value_hit_queue::TopFieldScoreDoc;
use crate::core::search::query::Query;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::top_docs::TopDocsLike;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_query::FunctionQuery;
use crate::queries::function::valuesource::norm_value_source::NormValueSource;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::check_hits::CheckHits;
use crate::test_framework::core::search::similarity::{SearchSimilarity, search_similarity};
use crate::test_framework::core::util::DefaultIndexSearchCRShared;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy,
  new_searcher_with_similarity, random,
};
use std::sync::Arc;

struct TestLongNormValueSource {
  dir: Arc<DirEnum>,
  searcher: DefaultIndexSearchCRShared<SearchSimilarity>,
}

impl TestLongNormValueSource {
  fn before_class() -> Result<Self> {
    let mut random = random();
    let dir = new_directory_shared(&mut random)?;
    let analyzer = MockAnalyzer::new(&mut random);
    let mut config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    config.set_merge_policy(new_log_merge_policy(&mut random)?);
    let similarity = classic_similarity::new();
    let iw = RandomIndexWriter::with_config(&mut random, dir.clone(), config);

    let mut doc = Document::new();
    doc.add(TextField::from_string(
      "text",
      "this is a test test test",
      Store::No,
    )?);
    iw.add_document_with_similarity(&mut random, doc, &similarity)?;

    let mut doc = Document::new();
    doc.add(TextField::from_string("text", "second test", Store::No)?);
    iw.add_document_with_similarity(&mut random, doc, &similarity)?;

    let reader = iw.get_reader(&mut random)?;
    let searcher =
      new_searcher_with_similarity(&mut random, Arc::new(reader), search_similarity(similarity))?;
    iw.close(&mut random)?;
    Ok(Self { dir, searcher })
  }

  fn after_class(self) -> Result<()> {
    self.searcher.get_index_reader().close()?;
    drop(self.searcher);
    self.dir.close()
  }
}

#[test]
fn test_norm() -> Result<()> {
  // A field without norms would be independent of the indexing similarity.
  // Here "text" is a TextField with norms, so use the same similarity at
  // indexing and search time.
  // This test owns its searcher, so it can use ClassicSimilarity for the entire fixture.
  let test = TestLongNormValueSource::before_class()?;
  assert_hits(
    &test.searcher,
    FunctionQuery::new(NormValueSource::new("text")).into(),
    [0.0, 0.0],
  )?;
  test.after_class()
}

fn assert_hits(
  searcher: &DefaultIndexSearchCRShared<SearchSimilarity>,
  q: Query,
  scores: [f32; 2],
) -> Result<()> {
  let mut expected = Vec::with_capacity(scores.len());
  let mut expected_docs = Vec::with_capacity(scores.len());
  for (i, score) in scores.into_iter().enumerate() {
    expected_docs.push(i as i32);
    expected.push(TopFieldScoreDoc::Score(ScoreDoc::new(i as i32, score)));
  }
  let docs = searcher.search_with_sort(
    q.clone(),
    2,
    Sort::with_fields([SortField::new(Some("id"), SortFieldType::String)?])?,
  )?;
  // To inspect the explanation for each hit while debugging:
  // for hit in docs.score_docs() {
  //   println!("{}", searcher.explain(q.clone(), hit.doc())?);
  // }
  CheckHits::check_hits(&mut random(), q.clone(), "", searcher, &expected_docs)?;
  CheckHits::check_hits_query(&q, &expected, docs.score_docs(), &expected_docs)?;
  CheckHits::check_explanations(&q, "", searcher)?;

  Ok(())
}
