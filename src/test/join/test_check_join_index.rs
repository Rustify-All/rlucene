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
use crate::core::document::string_field::StringField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::no_merge_policy::NoMergePolicy;
use crate::core::index::term::Term;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::term_query::TermQuery;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::join::{CheckJoinIndex, QueryBitSetProducer};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_merge_policy_with_mock_mp, random,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestCheckJoinIndex;
#[test]
fn test_no_parent() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let num_docs = TestUtil::next_int(&mut random, 1, 3);
  for _ in 0..num_docs {
    w.add_document(&mut random, Document::new())?;
  }
  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let parents_filter = QueryBitSetProducer::new(MatchNoDocsQuery::new());
  let result = catch_unwind(AssertUnwindSafe(|| {
    assert!(matches!(
      CheckJoinIndex::check(reader.clone(), &parents_filter),
      Err(error) if error.is_illegal_state_error()
    ));
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    reader.close()?;
    dir.close()
  }));
  IOUtils::finally_caught_result(result, close_result)
}

#[test]
fn test_orphans() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_merge_policy_with_mock_mp(&mut random, false)?);
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  {
    // Add a first valid block
    let mut block = Vec::new();
    let num_children = TestUtil::next_int(&mut random, 0, 3);
    for _ in 0..num_children {
      block.push(Document::new());
    }
    let mut parent = Document::new();
    parent.add(StringField::from_string("parent", "true", Store::No)?);
    block.push(parent);
    w.add_documents(&mut random, block)?;
  }

  {
    // Then a block with no parent
    let mut block = Vec::new();
    let num_children = TestUtil::next_int(&mut random, 1, 3);
    for _ in 0..num_children {
      block.push(Document::new());
    }
    w.add_documents(&mut random, block)?;
  }

  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;
  let parents_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("parent", "true")));
  let result = catch_unwind(AssertUnwindSafe(|| {
    assert!(matches!(
      CheckJoinIndex::check(reader.clone(), &parents_filter),
      Err(error) if error.is_illegal_state_error()
    ));
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    reader.close()?;
    dir.close()
  }));
  IOUtils::finally_caught_result(result, close_result)
}

#[test]
fn test_inconsistent_deletes() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(NoMergePolicy::default()); // so that deletions don't trigger merges
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let mut block = Vec::new();
  let num_children = TestUtil::next_int(&mut random, 1, 3);
  for i in 0..num_children {
    let mut doc = Document::new();
    doc.add(StringField::from_string("child", i.to_string(), Store::No)?);
    block.push(doc);
  }
  let mut parent = Document::new();
  parent.add(StringField::from_string("parent", "true", Store::No)?);
  block.push(parent);
  w.add_documents(&mut random, block)?;

  if random.random() {
    w.delete_documents_with_terms(&mut random, vec![Term::from_text("parent", "true")])?;
  } else {
    // delete any of the children
    let child = random.random_range(0..num_children).to_string();
    w.delete_documents_with_terms(&mut random, vec![Term::from_text("child", child)])?;
  }

  let reader = Arc::new(w.get_reader(&mut random)?);
  w.close(&mut random)?;

  let parents_filter = QueryBitSetProducer::new(TermQuery::new(Term::from_text("parent", "true")));
  let result = catch_unwind(AssertUnwindSafe(|| {
    assert!(matches!(
      CheckJoinIndex::check(reader.clone(), &parents_filter),
      Err(error) if error.is_illegal_state_error()
    ));
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    reader.close()?;
    dir.close()
  }));
  IOUtils::finally_caught_result(result, close_result)
}
