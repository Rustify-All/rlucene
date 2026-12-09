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
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::query::Query;
use crate::core::store::directory::Directory;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::queries::span::span_not_query::SpanNotQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::lucene_test_case::{new_directory_shared, random};
use std::sync::Arc;

/// Basic tests for SpanNotQuery.
#[allow(dead_code)] // for quick search
struct TestSpanNotQuery;

#[test]
fn test_hashcode_equals() -> Result<()> {
  let q1 = SpanTermQuery::new(Term::from_text("field", "foo"));
  let q2 = SpanTermQuery::new(Term::from_text("field", "bar"));
  let q3 = SpanTermQuery::new(Term::from_text("field", "baz"));

  let not1: Query = SpanNotQuery::new(q1.into(), q2.clone().into())?.into();
  let not2: Query = SpanNotQuery::new(q2.into(), q3.into())?.into();
  // Java's QueryUtils.check also checks inequality against a different query class.
  let other = MatchNoDocsQuery::new().into();
  QueryUtils::check_from_query(&not1);
  QueryUtils::check_unequal(&not1, &other);
  QueryUtils::check_from_query(&not2);
  QueryUtils::check_unequal(&not2, &other);
  QueryUtils::check_unequal(&not1, &not2);
  Ok(())
}

#[test]
fn test_different_field() {
  let q1 = SpanTermQuery::new(Term::from_text("field1", "foo"));
  let q2 = SpanTermQuery::new(Term::from_text("field2", "bar"));
  let Err(expected) = SpanNotQuery::new(q1.into(), q2.into()) else {
    panic!("expected an illegal-argument error");
  };
  let LuceneErrorKind::IllegalArgument(error) = expected.kind() else {
    panic!("expected an illegal-argument error, got {expected:?}");
  };
  assert!(error.message.contains("must have same field"));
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
  let query2 = SpanTermQuery::new(Term::from_text("foo", "baz"));
  let Err(expected) =
    SpanNotQuery::new(query.into(), query2.into()).and_then(|query| searcher.search(query, 5))
  else {
    panic!("expected an illegal-state error");
  };
  let LuceneErrorKind::IllegalState(error) = expected.kind() else {
    panic!("expected an illegal-state error, got {expected:?}");
  };
  assert!(error.message.contains("was indexed without position data"));

  reader.close()?;
  dir.close()
}
