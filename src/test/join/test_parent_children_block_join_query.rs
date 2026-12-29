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
use super::test_join_util::numeric_doc_values_score_query;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::document::string_field::StringField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::query::Query;
use crate::core::search::term_query::TermQuery;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::join::{ParentChildrenBlockJoinQuery, QueryBitSetProducer};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_merge_policy_with_mock_mp, new_searcher,
  random,
};
use rand::RngExt;

#[allow(dead_code)] // for quick search
struct TestParentChildrenBlockJoinQuery;
#[test]
fn test_parent_children_block_join_query() -> Result<()> {
  let mut random = random();
  let num_parent_docs = 8 + random.random_range(0..8);
  let max_child_docs_per_parent = 8 + random.random_range(0..8);

  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  for _ in 0..num_parent_docs {
    let num_child_docs = random.random_range(0..max_child_docs_per_parent);
    let mut docs = Vec::with_capacity(num_child_docs + 1);
    for j in 0..num_child_docs {
      let mut child_doc = Document::new();
      child_doc.add(StringField::from_string("type", "child", Store::No)?);
      child_doc.add(NumericDocValuesField::new("score", (j + 1) as i64));
      docs.push(child_doc);
    }

    let mut paren_doc = Document::new();
    paren_doc.add(StringField::from_string("type", "parent", Store::No)?);
    paren_doc.add(NumericDocValuesField::new(
      "num_child_docs",
      num_child_docs as i64,
    ));
    docs.push(paren_doc);
    writer.add_documents(&mut random, docs)?;
  }

  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let searcher = new_searcher(&mut random, reader)?;
  let parent_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("type", "parent")));
  let mut builder = Builder::new();
  builder.add(
    TermQuery::new(Term::from_text("type", "child")),
    Occur::Filter,
  )?;
  builder.add(numeric_doc_values_score_query("score"), Occur::Should)?;
  let child_query: Query = builder.build().into();

  let parent_docs = searcher.search(
    TermQuery::new(Term::from_text("type", "parent")),
    num_parent_docs,
  )?;
  assert_eq!(parent_docs.score_docs.len(), num_parent_docs);
  for parent_score_doc in &parent_docs.score_docs {
    let leaves = searcher.get_leaf_contexts()?;
    let leaf_reader = &leaves[ReaderUtil::sub_index_with_leaves(parent_score_doc.doc, leaves)];
    let mut numeric_doc_values_field = leaf_reader
      .reader()
      .get_numeric_doc_values("num_child_docs")?
      .unwrap();
    numeric_doc_values_field.advance(parent_score_doc.doc - leaf_reader.doc_base as i32)?;
    let expected_child_docs = numeric_doc_values_field.long_value()?;

    let parent_children_block_join_query = ParentChildrenBlockJoinQuery::new(
      parent_filter.clone(),
      child_query.clone(),
      parent_score_doc.doc,
    );
    let top_docs = searcher.search(parent_children_block_join_query, max_child_docs_per_parent)?;
    assert_eq!(expected_child_docs, top_docs.total_hits.value() as i64);
    if expected_child_docs > 0 {
      for (i, child_score_doc) in top_docs.score_docs.iter().enumerate() {
        assert_eq!(expected_child_docs as f32 - i as f32, child_score_doc.score);
      }
    }
  }

  searcher.get_index_reader().close()?;
  dir.close()
}
