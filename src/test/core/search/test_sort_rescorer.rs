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
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::search::double_values_source::{self, DoubleValuesSource};
use crate::core::search::rescorer::Rescorer;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::sort_rescorer::SortRescorer;
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::similarity::{SearchSimilarity, search_similarity};
use crate::test_framework::core::util::DefaultIndexSearchCRShared;
use crate::test_framework::core::util::lucene_test_case::{
  at_least_usize, new_directory_shared, new_index_writer_config, new_searcher,
  new_searcher_with_reader_and_similarity, new_string_field, new_text_field, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::collections::HashMap;
use std::sync::Arc;

struct TestSortRescorer {
  searcher: DefaultIndexSearchCRShared<SearchSimilarity>,
  dir: Arc<DirEnum>,
}
impl TestSortRescorer {
  fn set_up() -> Result<Self> {
    let mut random = random();
    let dir = new_directory_shared(&mut random)?;
    let config = new_index_writer_config(&mut random)?;
    let iw = RandomIndexWriter::with_config(&mut random, dir.clone(), config);
    // TODO: Stabilize the first-pass ranking so it can use randomized searcher settings.
    let similarity = classic_similarity::new();
    let mut field_types = HashMap::new();

    let mut doc = Document::new();
    doc.add(new_string_field(
      &mut random,
      "id",
      "1",
      Store::Yes,
      &mut field_types,
    )?);
    doc.add(new_text_field(
      &mut random,
      "body",
      "some contents and more contents",
      Store::No,
      &mut field_types,
    )?);
    doc.add(NumericDocValuesField::new("popularity", 5));
    iw.add_document_with_similarity(&mut random, doc, &similarity)?;

    let mut doc = Document::new();
    doc.add(new_string_field(
      &mut random,
      "id",
      "2",
      Store::Yes,
      &mut field_types,
    )?);
    doc.add(new_text_field(
      &mut random,
      "body",
      "another document with different contents",
      Store::No,
      &mut field_types,
    )?);
    doc.add(NumericDocValuesField::new("popularity", 20));
    iw.add_document_with_similarity(&mut random, doc, &similarity)?;

    let mut doc = Document::new();
    doc.add(new_string_field(
      &mut random,
      "id",
      "3",
      Store::Yes,
      &mut field_types,
    )?);
    doc.add(new_text_field(
      &mut random,
      "body",
      "crappy contents",
      Store::No,
      &mut field_types,
    )?);
    doc.add(NumericDocValuesField::new("popularity", 2));
    iw.add_document_with_similarity(&mut random, doc, &similarity)?;

    let reader = iw.get_reader(&mut random)?;
    // TODO: Use a randomized searcher once the fixed score order is reliable.
    let searcher =
      new_searcher_with_reader_and_similarity(Arc::new(reader), search_similarity(similarity))?;
    iw.close(&mut random)?;
    Ok(Self { searcher, dir })
  }
  fn tear_down(self) -> Result<()> {
    self.searcher.get_index_reader().close()?;
    self.dir.close()
  }
}

#[test]
fn test_basic() -> Result<()> {
  let test = TestSortRescorer::set_up()?;
  let searcher = &test.searcher;
  let query = TermQuery::new(Term::from_text("body", "contents"));
  let r = searcher.get_index_reader();
  // First pass only.
  let hits = searcher.search(query.clone(), 10)?;
  assert_eq!(3, hits.total_hits().value);
  assert_eq!(
    Some("3"),
    r.stored_fields()?
      .document(hits.score_docs()[0].doc)?
      .get("id")?
      .as_deref()
  );
  assert_eq!(
    Some("1"),
    r.stored_fields()?
      .document(hits.score_docs()[1].doc)?
      .get("id")?
      .as_deref()
  );
  assert_eq!(
    Some("2"),
    r.stored_fields()?
      .document(hits.score_docs()[2].doc)?
      .get("id")?
      .as_deref()
  );

  // Now rescore.
  // Rerank the first-pass hits by decreasing popularity.
  let sort = Sort::with_fields([SortField::with_reverse(
    Some("popularity"),
    SortFieldType::Int,
    true,
  )?])?;
  let rescorer = SortRescorer::new(sort);
  let hits = rescorer.rescore(searcher, &hits, 10)?;
  assert_eq!(3, hits.total_hits().value);
  assert_eq!(
    Some("2"),
    r.stored_fields()?
      .document(hits.score_docs()[0].doc())?
      .get("id")?
      .as_deref()
  );
  assert_eq!(
    Some("1"),
    r.stored_fields()?
      .document(hits.score_docs()[1].doc())?
      .get("id")?
      .as_deref()
  );
  assert_eq!(
    Some("3"),
    r.stored_fields()?
      .document(hits.score_docs()[2].doc())?
      .get("id")?
      .as_deref()
  );

  let doc = hits.score_docs()[0].doc();
  let expl = rescorer
    .explain(searcher, searcher.explain(query, doc)?, doc)?
    .to_string();
  // Confirm that the explanation breaks out the individual sort fields.
  assert!(
    expl.contains("= sort field <int: \"popularity\">! value=20"),
    "{expl}"
  );
  // Confirm that the explanation includes first-pass details.
  assert!(expl.contains("= first pass score"), "{expl}");
  assert!(expl.contains("body:contents in"), "{expl}");
  test.tear_down()
}

#[test]
fn test_double_values_source_sort() -> Result<()> {
  let test = TestSortRescorer::set_up()?;
  let searcher = &test.searcher;
  let query = TermQuery::new(Term::from_text("body", "contents"));
  let r = searcher.get_index_reader();
  // First pass only.
  let hits = searcher.search(query.clone(), 10)?;
  assert_eq!(3, hits.total_hits().value);
  assert_eq!(
    Some("3"),
    r.stored_fields()?
      .document(hits.score_docs()[0].doc)?
      .get("id")?
      .as_deref()
  );
  assert_eq!(
    Some("1"),
    r.stored_fields()?
      .document(hits.score_docs()[1].doc)?
      .get("id")?
      .as_deref()
  );
  assert_eq!(
    Some("2"),
    r.stored_fields()?
      .document(hits.score_docs()[2].doc)?
      .get("id")?
      .as_deref()
  );

  // Now rescore.
  let source = double_values_source::from_long_field("popularity");
  // Sort by the same descending popularity, this time through a double values source.
  let sort = Sort::with_fields([source.get_sort_field(true)?])?;
  let rescorer = SortRescorer::new(sort);
  let hits = rescorer.rescore(searcher, &hits, 10)?;
  assert_eq!(3, hits.total_hits().value);
  assert_eq!(
    Some("2"),
    r.stored_fields()?
      .document(hits.score_docs()[0].doc())?
      .get("id")?
      .as_deref()
  );
  assert_eq!(
    Some("1"),
    r.stored_fields()?
      .document(hits.score_docs()[1].doc())?
      .get("id")?
      .as_deref()
  );
  assert_eq!(
    Some("3"),
    r.stored_fields()?
      .document(hits.score_docs()[2].doc())?
      .get("id")?
      .as_deref()
  );

  let doc = hits.score_docs()[0].doc();
  let expl = rescorer
    .explain(searcher, searcher.explain(query, doc)?, doc)?
    .to_string();
  // Confirm that the explanation breaks out the individual sort fields.
  assert!(
    expl.contains("= sort field <double(popularity)>! value=20.0"),
    "{expl}"
  );
  // Confirm that the explanation includes first-pass details.
  assert!(expl.contains("= first pass score"), "{expl}");
  assert!(expl.contains("body:contents in"), "{expl}");
  test.tear_down()
}

#[test]
fn test_random() -> Result<()> {
  let test = TestSortRescorer::set_up()?;
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let num_docs = at_least_usize(&mut random, 1000);
  let w = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut id_to_num = vec![0; num_docs];
  let max_value = TestUtil::next_int(&mut random, 10, 1000000);
  let mut field_types = HashMap::new();
  for (i, num) in id_to_num.iter_mut().enumerate() {
    let mut doc = Document::new();
    doc.add(new_string_field(
      &mut random,
      "id",
      i.to_string(),
      Store::Yes,
      &mut field_types,
    )?);
    let num_tokens = TestUtil::next_int(&mut random, 1, 10);
    let b = "a ".repeat(num_tokens as usize);
    doc.add(new_text_field(
      &mut random,
      "field",
      b,
      Store::No,
      &mut field_types,
    )?);
    *num = random.random_range(0..max_value);
    doc.add(NumericDocValuesField::new("num", i64::from(*num)));
    w.add_document(&mut random, doc)?;
  }
  let r = w.get_reader(&mut random)?;
  w.close(&mut random)?;
  let s = new_searcher(&mut random, r)?;
  let num_hits = TestUtil::next_usize(&mut random, 1, num_docs);
  let reverse = random.random();
  let hits = s.search(TermQuery::new(Term::from_text("field", "a")), num_hits)?;
  let rescorer = SortRescorer::new(Sort::with_fields([SortField::with_reverse(
    Some("num"),
    SortFieldType::Int,
    reverse,
  )?])?);
  let hits2 = rescorer.rescore(&s, &hits, num_hits)?;

  let mut expected: Vec<_> = hits.score_docs().iter().map(|hit| hit.doc).collect();
  let mut stored_fields = s.stored_fields()?;
  expected.sort_by(|&a, &b| {
    let mut value = |doc| {
      let d = stored_fields.document(doc).unwrap();
      let id = d.get("id").unwrap().unwrap().parse::<usize>().unwrap();
      id_to_num[id]
    };
    let av = value(a);
    let bv = value(b);
    let order = if reverse { bv.cmp(&av) } else { av.cmp(&bv) };
    // Break ties by document ID.
    // Use ascending order for this tie-break even when the primary sort is descending.
    order.then_with(|| a.cmp(&b))
  });
  let mut fail = false;
  for (i, doc) in expected.iter().enumerate() {
    fail |= *doc != hits2.score_docs()[i].doc();
  }
  assert!(!fail);
  s.get_index_reader().close()?;
  dir.close()?;
  test.tear_down()
}
