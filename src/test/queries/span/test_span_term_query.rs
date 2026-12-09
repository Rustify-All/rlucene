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
use crate::core::index::term::Term;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::Query;
use crate::core::store::directory::Directory;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::lucene_test_case::{new_directory_shared, random};
use std::sync::Arc;

/// Basic tests for SpanTermQuery.
#[allow(dead_code)] // for quick search
struct TestSpanTermQuery;

#[test]
fn test_hashcode_equals() {
  let q1: Query = SpanTermQuery::new(Term::from_text("field", "foo")).into();
  let q2: Query = SpanTermQuery::new(Term::from_text("field", "bar")).into();
  QueryUtils::check_from_query(&q1);
  QueryUtils::check_from_query(&q2);
  QueryUtils::check_unequal(&q1, &q2);
}

#[test]
fn test_no_positions() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();
  doc.add(StringField::from_string("foo", "bar", Store::No)?);
  writer.add_document(&mut random, doc)?;

  let reader = Arc::new(writer.get_reader(&mut random)?);
  writer.close(&mut random)?;

  let searcher = IndexSearcher::new(reader.clone().get_context()?)?;
  let query = SpanTermQuery::new(Term::from_text("foo", "bar"));
  let Err(error) = searcher.search(query, 5) else {
    panic!("expected an illegal-state error");
  };
  let LuceneErrorKind::IllegalState(error) = error.kind() else {
    panic!("expected an illegal-state error, got {error:?}");
  };
  assert!(error.message.contains("was indexed without position data"));

  reader.close()?;
  dir.close()
}
