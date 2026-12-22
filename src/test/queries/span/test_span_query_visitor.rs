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
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::multi_term_query::MultiTermQuerySet;
use crate::core::search::phrase_query::Builder as PhraseQueryBuilder;
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::query_visitor::term_collector;
use crate::core::search::term_query::TermQuery;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use std::collections::HashSet;

#[allow(dead_code)] // for quick search
struct TestSpanQueryVisitor;

fn query() -> Result<Query> {
  let mut query = BooleanQueryBuilder::new();
  query.add(TermQuery::new(Term::from_text("field1", "t1")), Occur::Must)?;

  let mut inner = BooleanQueryBuilder::new();
  inner.add(
    TermQuery::new(Term::from_text("field1", "tm2")),
    Occur::Should,
  )?;
  inner.add(
    BoostQuery::new(TermQuery::new(Term::from_text("field1", "tm3")), 2.0)?,
    Occur::Should,
  )?;
  query.add(inner.build(), Occur::Must)?;

  let mut phrase = PhraseQueryBuilder::new();
  phrase.add_term(Term::from_text("field1", "term4"))?;
  phrase.add_term(Term::from_text("field1", "term5"))?;
  query.add(BoostQuery::new(phrase.build()?, 3.0)?, Occur::Must)?;
  query.add(
    SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text("field1", "term6")).into(),
        SpanTermQuery::new(Term::from_text("field1", "term7")).into(),
      ],
      2,
      true,
    )?,
    Occur::Must,
  )?;
  query.add(
    TermQuery::new(Term::from_text("field1", "term8")),
    Occur::MustNot,
  )?;
  query.add(
    MultiTermQuerySet::from(PrefixQuery::new(Term::from_text("field1", "term9"))?),
    Occur::Should,
  )?;

  let mut field2 = BooleanQueryBuilder::new();
  field2.add(
    BoostQuery::new(TermQuery::new(Term::from_text("field2", "term10")), 3.0)?,
    Occur::Must,
  )?;
  query.add(BoostQuery::new(field2.build(), 2.0)?, Occur::Should)?;
  Ok(query.build().into())
}

#[test]
fn test_extract_terms_equivalent() -> Result<()> {
  let mut terms = HashSet::new();
  let expected = HashSet::from([
    Term::from_text("field1", "t1"),
    Term::from_text("field1", "tm2"),
    Term::from_text("field1", "tm3"),
    Term::from_text("field1", "term4"),
    Term::from_text("field1", "term5"),
    Term::from_text("field1", "term6"),
    Term::from_text("field1", "term7"),
    Term::from_text("field2", "term10"),
  ]);
  query()?.visit(&mut term_collector(&mut terms))?;
  assert_eq!(expected, terms);
  Ok(())
}
