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
use crate::core::document::fields::Fields;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::term::Term;
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::multi_term_query::MultiTermQuerySet;
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::regexp_query::RegexpQuery;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_first_query::SpanFirstQuery;
use crate::queries::span::span_multi_term_query_wrapper::{
  SpanMultiTermQueryWrapper, SpanRewriteMethod, TopTermsSpanBooleanQueryRewrite,
};
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_not_query::SpanNotQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_position_range_query::SpanPositionRangeQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_searcher, new_text_field, random,
};
use crate::test_framework::core::util::{DefaultCRReaderShared, DefaultIndexSearchCRShared};
use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::sync::Arc;

const FIELD: &str = "field";

/// Tests `SpanMultiTermQueryWrapper` with wildcard, prefix, and fuzzy queries.
struct TestSpanMultiTermQueryWrapper {
  directory: Arc<DirEnum>,
  reader: DefaultCRReaderShared,
  searcher: DefaultIndexSearchCRShared,
}

impl TestSpanMultiTermQueryWrapper {
  fn set_up() -> Result<Self> {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let writer = RandomIndexWriter::new(&mut random, directory.clone())?;
    let mut doc = Document::new();
    let mut field_to_type = HashMap::new();
    doc.add(new_text_field(
      &mut random,
      FIELD,
      "",
      Store::No,
      &mut field_to_type,
    )?);

    for text in [
      "quick brown fox",
      "jumps over lazy broun dog",
      "jumps over extremely very lazy broxn dog",
    ] {
      let Some(Fields::Field(field)) = doc.get_field_mut(FIELD) else {
        panic!("expected field");
      };
      field.set_string_value(text)?;
      writer.add_document(&mut random, &mut doc)?;
    }

    let reader = Arc::new(writer.get_reader(&mut random)?);
    writer.close(&mut random)?;
    let searcher = new_searcher(&mut random, reader.clone())?;
    Ok(Self {
      directory,
      reader,
      searcher,
    })
  }

  fn tear_down(&self) -> Result<()> {
    self.reader.close()?;
    self.directory.close()
  }
}

#[test]
fn test_wildcard() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  let wildcard = WildcardQuery::new(Term::from_text(FIELD, "bro?n"))?;
  let span_wildcard = SpanMultiTermQueryWrapper::new(wildcard);
  // Will only match quick brown fox.
  let span_first = SpanFirstQuery::new(span_wildcard.into(), 2);
  assert_eq!(1, test.searcher.count(span_first)?);
  test.tear_down()
}

#[test]
fn test_prefix() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  let wildcard = WildcardQuery::new(Term::from_text(FIELD, "extrem*"))?;
  let span_wildcard = SpanMultiTermQueryWrapper::new(wildcard);
  // Will only match "jumps over extremely very lazy broxn dog".
  let span_first = SpanFirstQuery::new(span_wildcard.into(), 3);
  assert_eq!(1, test.searcher.count(span_first)?);
  test.tear_down()
}

#[test]
fn test_fuzzy() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  let fuzzy = FuzzyQuery::new(Term::from_text(FIELD, "broan"))?;
  let span_fuzzy = SpanMultiTermQueryWrapper::new(fuzzy);
  // Will not match quick brown fox.
  let span_range = SpanPositionRangeQuery::new(span_fuzzy.into(), 3, 6);
  assert_eq!(2, test.searcher.count(span_range)?);
  test.tear_down()
}

#[test]
fn test_fuzzy2() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  // Maximum of 1 term expansion.
  let fuzzy = FuzzyQuery::with_options(Term::from_text(FIELD, "broan"), 1, 0, 1, false)?;
  let span_fuzzy = SpanMultiTermQueryWrapper::new(fuzzy);
  // Will only match jumps over lazy broun dog.
  let span_range = SpanPositionRangeQuery::new(span_fuzzy.into(), 0, 100);
  assert_eq!(1, test.searcher.count(span_range)?);
  test.tear_down()
}

#[test]
fn test_no_such_multi_terms_in_near() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  // An empty expansion must yield no matches for the near query without
  // failing when the clause returns no spans.
  let fuzzy_no_such = FuzzyQuery::with_options(Term::from_text(FIELD, "noSuch"), 1, 0, 1, false)?;
  let span_no_such: SpanQueryEnum = SpanMultiTermQueryWrapper::new(fuzzy_no_such).into();
  let term: SpanQueryEnum = SpanTermQuery::new(Term::from_text(FIELD, "brown")).into();
  let near = SpanNearQuery::new([term.clone(), span_no_such.clone()], 1, true)?;
  assert_eq!(0, test.searcher.count(near)?);
  // Flip order.
  let near = SpanNearQuery::new([span_no_such, term.clone()], 1, true)?;
  assert_eq!(0, test.searcher.count(near)?);

  let wc_no_such = WildcardQuery::new(Term::from_text(FIELD, "noSuch*"))?;
  let span_wc_no_such = SpanMultiTermQueryWrapper::new(wc_no_such);
  let near = SpanNearQuery::new([term.clone(), span_wc_no_such.into()], 1, true)?;
  assert_eq!(0, test.searcher.count(near)?);

  let rgx_no_such = RegexpQuery::new(Term::from_text(FIELD, "noSuch"))?;
  let span_rgx_no_such = SpanMultiTermQueryWrapper::new(rgx_no_such);
  let near = SpanNearQuery::new([term.clone(), span_rgx_no_such.into()], 1, true)?;
  assert_eq!(0, test.searcher.count(near)?);

  let prfx_no_such = PrefixQuery::new(Term::from_text(FIELD, "noSuch"))?;
  let span_prfx_no_such: SpanQueryEnum = SpanMultiTermQueryWrapper::new(prfx_no_such).into();
  let near = SpanNearQuery::new([term, span_prfx_no_such.clone()], 1, true)?;
  assert_eq!(0, test.searcher.count(near)?);

  // Test a single clause with no matching term.
  let near = SpanNearQuery::new([span_prfx_no_such.clone()], 1, true)?;
  assert_eq!(0, test.searcher.count(near)?);

  // Test two clauses with no matching term.
  let near = SpanNearQuery::new([span_prfx_no_such.clone(), span_prfx_no_such], 1, true)?;
  assert_eq!(0, test.searcher.count(near)?);
  test.tear_down()
}

#[test]
fn test_no_such_multi_terms_in_not_near() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  // An empty expansion in either clause of SpanNotQuery must not trigger a
  // field mismatch error.
  let fuzzy_no_such = FuzzyQuery::with_options(Term::from_text(FIELD, "noSuch"), 1, 0, 1, false)?;
  let span_no_such: SpanQueryEnum = SpanMultiTermQueryWrapper::new(fuzzy_no_such).into();
  let term: SpanQueryEnum = SpanTermQuery::new(Term::from_text(FIELD, "brown")).into();
  let not_near = SpanNotQuery::with_pre_post(term.clone(), span_no_such.clone(), 0, 0)?;
  assert_eq!(1, test.searcher.count(not_near)?);

  // Flip order.
  let not_near = SpanNotQuery::with_pre_post(span_no_such.clone(), term.clone(), 0, 0)?;
  assert_eq!(0, test.searcher.count(not_near)?);

  // Neither clause has a matching term.
  let not_near = SpanNotQuery::with_pre_post(span_no_such.clone(), span_no_such, 0, 0)?;
  assert_eq!(0, test.searcher.count(not_near)?);

  let wc_no_such = WildcardQuery::new(Term::from_text(FIELD, "noSuch*"))?;
  let span_wc_no_such = SpanMultiTermQueryWrapper::new(wc_no_such);
  let not_near = SpanNotQuery::with_pre_post(term.clone(), span_wc_no_such.into(), 0, 0)?;
  assert_eq!(1, test.searcher.count(not_near)?);

  let rgx_no_such = RegexpQuery::new(Term::from_text(FIELD, "noSuch"))?;
  let span_rgx_no_such = SpanMultiTermQueryWrapper::new(rgx_no_such);
  let not_near = SpanNotQuery::with_pre_post(term.clone(), span_rgx_no_such.into(), 1, 1)?;
  assert_eq!(1, test.searcher.count(not_near)?);

  let prfx_no_such = PrefixQuery::new(Term::from_text(FIELD, "noSuch"))?;
  let span_prfx_no_such = SpanMultiTermQueryWrapper::new(prfx_no_such);
  let not_near = SpanNotQuery::with_pre_post(term, span_prfx_no_such.into(), 1, 1)?;
  assert_eq!(1, test.searcher.count(not_near)?);
  test.tear_down()
}

#[test]
fn test_no_such_multi_terms_in_or() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  // Ignore an empty expansion and keep hits from the other OR clause.
  // A missing spans iterator must not cause a failure.
  let fuzzy_no_such = FuzzyQuery::with_options(Term::from_text(FIELD, "noSuch"), 1, 0, 1, false)?;
  let span_no_such: SpanQueryEnum = SpanMultiTermQueryWrapper::new(fuzzy_no_such).into();
  let term: SpanQueryEnum = SpanTermQuery::new(Term::from_text(FIELD, "brown")).into();
  let near = SpanOrQuery::new([term.clone(), span_no_such.clone()])?;
  assert_eq!(1, test.searcher.count(near)?);

  // Flip order.
  let near = SpanOrQuery::new([span_no_such, term.clone()])?;
  assert_eq!(1, test.searcher.count(near)?);

  let wc_no_such = WildcardQuery::new(Term::from_text(FIELD, "noSuch*"))?;
  let span_wc_no_such = SpanMultiTermQueryWrapper::new(wc_no_such);
  let near = SpanOrQuery::new([term.clone(), span_wc_no_such.into()])?;
  assert_eq!(1, test.searcher.count(near)?);

  let rgx_no_such = RegexpQuery::new(Term::from_text(FIELD, "noSuch"))?;
  let span_rgx_no_such = SpanMultiTermQueryWrapper::new(rgx_no_such);
  let near = SpanOrQuery::new([term.clone(), span_rgx_no_such.into()])?;
  assert_eq!(1, test.searcher.count(near)?);

  let prfx_no_such = PrefixQuery::new(Term::from_text(FIELD, "noSuch"))?;
  let span_prfx_no_such: SpanQueryEnum = SpanMultiTermQueryWrapper::new(prfx_no_such).into();
  let near = SpanOrQuery::new([term, span_prfx_no_such.clone()])?;
  assert_eq!(1, test.searcher.count(near)?);

  let near = SpanOrQuery::new([span_prfx_no_such.clone()])?;
  assert_eq!(0, test.searcher.count(near)?);

  let near = SpanOrQuery::new([span_prfx_no_such.clone(), span_prfx_no_such])?;
  assert_eq!(0, test.searcher.count(near)?);
  test.tear_down()
}

#[test]
fn test_no_such_multi_terms_in_span_first() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  // SpanFirstQuery has historically handled empty expansions correctly.
  let fuzzy_no_such = FuzzyQuery::with_options(Term::from_text(FIELD, "noSuch"), 1, 0, 1, false)?;
  let span_no_such = SpanMultiTermQueryWrapper::new(fuzzy_no_such);
  let span_first = SpanFirstQuery::new(span_no_such.into(), 10);
  assert_eq!(0, test.searcher.count(span_first)?);

  let wc_no_such = WildcardQuery::new(Term::from_text(FIELD, "noSuch*"))?;
  let span_wc_no_such = SpanMultiTermQueryWrapper::new(wc_no_such);
  let span_first = SpanFirstQuery::new(span_wc_no_such.into(), 10);
  assert_eq!(0, test.searcher.count(span_first)?);

  let rgx_no_such = RegexpQuery::new(Term::from_text(FIELD, "noSuch"))?;
  let span_rgx_no_such = SpanMultiTermQueryWrapper::new(rgx_no_such);
  let span_first = SpanFirstQuery::new(span_rgx_no_such.into(), 10);
  assert_eq!(0, test.searcher.count(span_first)?);

  let prfx_no_such = PrefixQuery::new(Term::from_text(FIELD, "noSuch"))?;
  let span_prfx_no_such = SpanMultiTermQueryWrapper::new(prfx_no_such);
  let span_first = SpanFirstQuery::new(span_prfx_no_such.into(), 10);
  assert_eq!(0, test.searcher.count(span_first)?);
  test.tear_down()
}

#[test]
fn test_wrapped_query_is_not_modified() -> Result<()> {
  let test = TestSpanMultiTermQueryWrapper::set_up()?;
  let prefix: MultiTermQuerySet = PrefixQuery::new(Term::from_text(FIELD, "test"))?.into();
  let hasher = BuildHasherDefault::<DefaultHasher>::default();
  let prefix_hash = hasher.hash_one(&prefix);
  let mut wrapper = SpanMultiTermQueryWrapper::new(prefix);
  assert_eq!(prefix_hash, hasher.hash_one(wrapper.get_wrapped_query()));

  wrapper.set_rewrite_method(SpanRewriteMethod::TopTerms(
    TopTermsSpanBooleanQueryRewrite::new(1),
  ));
  assert_eq!(prefix_hash, hasher.hash_one(wrapper.get_wrapped_query()));
  test.tear_down()
}
