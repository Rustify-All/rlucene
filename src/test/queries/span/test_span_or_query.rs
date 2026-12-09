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

use crate::core::index::term::Term;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::search::query_utils::QueryUtils;

/// Basic tests for SpanOrQuery.
#[allow(dead_code)] // for quick search
struct TestSpanOrQuery;

#[test]
fn test_hashcode_equals() -> Result<()> {
  let q1 = SpanTermQuery::new(Term::from_text("field", "foo"));
  let q2 = SpanTermQuery::new(Term::from_text("field", "bar"));
  let q3 = SpanTermQuery::new(Term::from_text("field", "baz"));

  let or1: Query = SpanOrQuery::new([q1.into(), q2.clone().into()])?.into();
  let or2: Query = SpanOrQuery::new([q2.into(), q3.into()])?.into();
  QueryUtils::check_from_query(&or1);
  QueryUtils::check_from_query(&or2);
  QueryUtils::check_unequal(&or1, &or2);
  Ok(())
}

#[test]
fn test_span_or_empty() -> Result<()> {
  let a = SpanOrQuery::new([])?;
  let b = SpanOrQuery::new([])?;
  assert!(a == b, "empty should equal");
  Ok(())
}

#[test]
fn test_different_field() {
  let q1 = SpanTermQuery::new(Term::from_text("field1", "foo"));
  let q2 = SpanTermQuery::new(Term::from_text("field2", "bar"));
  let Err(expected) = SpanOrQuery::new([q1.into(), q2.into()]) else {
    panic!("expected an illegal-argument error");
  };
  let LuceneErrorKind::IllegalArgument(error) = expected.kind() else {
    panic!("expected an illegal-argument error, got {expected:?}");
  };
  assert!(error.message.contains("must have same field"));
}
