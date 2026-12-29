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
use crate::core::document::field::{Field, Store};
use crate::core::document::field_type::FieldType;
use crate::core::index::bytes_ref::{BytesRef, BytesRefValue};
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::no_merge_policy::NoMergePolicy;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::disjunction_max_query::DisjunctionMaxQuery;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::multi_phrase_query::{
  Builder as MultiPhraseQueryBuilder, MultiPhraseQuery,
};
use crate::core::search::multi_term_query::MultiTermQuery;
use crate::core::search::query::{Query, QueryBase};
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::weight::Weight;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::store::directory::DirEnum;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_query::SpanQueryEnum;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::sandbox::search::phrase_wildcard_query::{
  Builder as PhraseWildcardQueryBuilder, PhraseWildcardQuery, TestCounters,
};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_searcher, new_text_field, random,
};
use crate::test_framework::core::util::{DefaultCRReaderShared, DefaultIndexSearchCRShared};
use rand::RngExt;
use rand::rngs::StdRng;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const MAX_DOCS: usize = 1000;
const FIELDS: [&str; 4] = ["title", "author", "category", "other"];

/// Tests [PhraseWildcardQuery] against [MultiPhraseQuery] and [SpanNearQuery].
///
/// With segment optimization disabled, the queries should produce the same ranking and scores.
/// With it enabled, scores may change and ranking usually stays the same.
struct TestPhraseWildcardQuery {
  directory: Arc<DirEnum>,
  reader: DefaultCRReaderShared,
  searcher: DefaultIndexSearchCRShared,
  different_score_expected_for_span_near_query: bool,
  random: StdRng,
}

impl TestPhraseWildcardQuery {
  fn set_up() -> Result<Self> {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let mut config = new_index_writer_config(&mut random)?;
    // Prevent the writer from accidentally merging the two test segments.
    config.set_merge_policy(NoMergePolicy::default());
    let writer = RandomIndexWriter::with_config(&mut random, directory.clone(), config);
    // Keep the two test segments separate.
    writer.set_do_random_force_merge(false);
    Self::add_segments(&writer, &mut random)?;
    let reader = Arc::new(writer.get_reader(&mut random)?);
    writer.close(&mut random)?;
    let searcher = new_searcher(&mut random, reader.clone())?;
    assert_eq!(
      2,
      searcher.get_leaf_contexts()?.len(),
      "test relies on 2 segments"
    );
    Ok(Self {
      directory,
      reader,
      searcher,
      different_score_expected_for_span_near_query: false,
      random,
    })
  }

  fn tear_down(&self) -> Result<()> {
    self.reader.close()?;
    self.directory.close()
  }
}

#[test]
fn test_one_multi_term() -> Result<()> {
  let test = TestPhraseWildcardQuery::set_up()?;
  test.search_and_check_results(FIELDS[1], 100, &["eric", "br*"])?;
  test
    .assert_counters()?
    .single_term_analysis(1)
    .multi_term_analysis(1)
    .segment_use(4)
    .segment_skip(0);
  test.tear_down()
}

#[test]
fn test_two_multi_terms() -> Result<()> {
  let mut test = TestPhraseWildcardQuery::set_up()?;
  test.search_and_check_results(FIELDS[1], 100, &["e*", "b*"])?;
  test
    .assert_counters()?
    .single_term_analysis(0)
    .multi_term_analysis(2)
    .segment_use(4)
    .segment_skip(0);

  test.expect_different_score_for_span_near_query_with_multi_term_subset(|test| {
    test.search_and_check_results(FIELDS[2], 100, &["tim*", "t*"])?;
    test
      .assert_counters()?
      .single_term_analysis(0)
      .multi_term_analysis(2)
      .segment_use(2)
      .segment_skip(1);
    Ok(())
  })?;
  test.tear_down()
}

#[test]
fn test_three_multi_terms() -> Result<()> {
  let mut test = TestPhraseWildcardQuery::set_up()?;
  test.search_and_check_results(FIELDS[0], 100, &["t*", "ut?pi?", "e*"])?;
  test
    .assert_counters()?
    .single_term_analysis(0)
    .multi_term_analysis(3)
    .segment_use(4)
    .segment_skip(1);

  test.search_and_check_results(FIELDS[0], 100, &["t?e", "u*", "e*"])?;
  test
    .assert_counters()?
    .single_term_analysis(0)
    .multi_term_analysis(3)
    .segment_use(4)
    .segment_skip(1);

  test.expect_different_score_for_span_near_query_with_multi_term_subset(|test| {
    test.search_and_check_results(FIELDS[0], 100, &["t?e", "b*", "b*"])?;
    test
      .assert_counters()?
      .single_term_analysis(0)
      .multi_term_analysis(3)
      .segment_use(4)
      .segment_skip(1);
    Ok(())
  })?;
  test.tear_down()
}

#[test]
fn test_one_single_term_two_multi_terms() -> Result<()> {
  let test = TestPhraseWildcardQuery::set_up()?;
  test.search_and_check_results(FIELDS[0], 100, &["t*", "utopia", "e*"])?;
  test
    .assert_counters()?
    .single_term_analysis(1)
    .multi_term_analysis(2)
    .segment_use(4)
    .segment_skip(1);

  test.search_and_check_results(FIELDS[0], 100, &["t?e", "utopia", "e*"])?;
  test
    .assert_counters()?
    .single_term_analysis(1)
    .multi_term_analysis(2)
    .segment_use(4)
    .segment_skip(1);

  test.search_and_check_results(FIELDS[0], 100, &["t?a", "utopia", "e*"])?;
  test
    .assert_counters()?
    .single_term_analysis(1)
    .multi_term_analysis(1)
    .segment_use(3)
    .segment_skip(2);
  test.tear_down()
}

#[test]
fn test_term_does_not_match() -> Result<()> {
  let test = TestPhraseWildcardQuery::set_up()?;
  test.search_and_check_results(FIELDS[0], 100, &["nomatch", "e*"])?;
  // The non-matching single term stops the query before multi-term expansion
  // and creation of the phrase weight.
  test
    .assert_counters()?
    .single_term_analysis(1)
    .multi_term_analysis(0)
    .segment_use(2)
    .segment_skip(2);

  test.search_and_check_results(FIELDS[0], 100, &["t*", "nomatch", "e*"])?;
  test
    .assert_counters()?
    .single_term_analysis(1)
    .multi_term_analysis(0)
    .segment_use(2)
    .segment_skip(2);
  test.tear_down()
}

#[test]
fn test_no_multi_term() -> Result<()> {
  let test = TestPhraseWildcardQuery::set_up()?;
  test.search_and_check_results(FIELDS[0], 100, &["the", "utopia"])?;
  test.search_and_check_results(FIELDS[0], 100, &["utopia", "the"])?;
  test.search_and_check_results(FIELDS[0], 100, &["the", "experiment"])?;
  test.tear_down()
}

#[test]
fn test_max_expansions() -> Result<()> {
  let test = TestPhraseWildcardQuery::set_up()?;

  // PhraseWildcardQuery counts expansions per visited segment. MultiPhraseQuery and
  // SpanMultiTermQueryWrapper count distinct expansions globally, so verify the total directly
  // with the counters in PhraseWildcardQuery.
  test.assert_counters()?.clear();
  test.searcher.search(
    test.phrase_wildcard_query(FIELDS[1], 3, 0, true, &["e*", "b*"])?,
    MAX_DOCS,
  )?;
  // Both multi-terms could expand further, but the limit is three.
  test.assert_counters()?.expansion(3);

  test.assert_counters()?.clear();
  test.searcher.search(
    test.phrase_wildcard_query(FIELDS[0], 4, 0, true, &["t?e", "utopia", "e*"])?,
    MAX_DOCS,
  )?;
  // "utopia" only matches in the first segment, so the second segment has no expansions.
  test.assert_counters()?.expansion(2);
  test.tear_down()
}

#[test]
fn test_segment_optimization_single_field() -> Result<()> {
  let mut test = TestPhraseWildcardQuery::set_up()?;
  test.search_and_check_results_with_options(FIELDS[0], 100, 0, true, &["b*", "e*"])?;
  // Both multi-terms occur in both segments, for four segment accesses.
  test
    .assert_counters()?
    .multi_term_analysis(2)
    .segment_use(4)
    .segment_skip(0)
    .query_early_stop(0);

  test.search_and_check_results_with_options(FIELDS[0], 100, 0, true, &["t?e", "b*", "e*"])?;
  // "t?e" visits both segments and skips the second. Each later multi-term visits the first.
  // The two initial visits and one for each of "b*" and "e*" give four visits and one skip.
  test
    .assert_counters()?
    .multi_term_analysis(3)
    .segment_use(4)
    .segment_skip(1)
    .query_early_stop(0);

  test.search_and_check_results_with_options(FIELDS[0], 100, 0, true, &["t?e", "blind", "e*"])?;
  test
    .assert_counters()?
    .multi_term_analysis(1)
    .segment_use(3)
    .segment_skip(2)
    .query_early_stop(1);

  test.expect_different_score_for_span_near_query_with_multi_term_subset(|test| {
    test.search_and_check_results_with_options(FIELDS[2], 100, 0, true, &["tim*", "t*"])?;
    test
      .assert_counters()?
      .multi_term_analysis(2)
      .segment_use(2)
      .segment_skip(1)
      .query_early_stop(0);
    Ok(())
  })?;
  test.tear_down()
}

#[test]
fn test_multiple_phrase_wildcards() -> Result<()> {
  let mut test = TestPhraseWildcardQuery::set_up()?;
  let fields = [FIELDS[1], FIELDS[0], FIELDS[3]];
  test.search_and_check_results_multiple_phrase_wildcards(
    &fields,
    100,
    0,
    &[&["e*", "b*"], &["t?e", "utopia"]],
  )?;
  test.search_and_check_results_multiple_phrase_wildcards(
    &fields,
    100,
    0,
    &[&["e*", "b*"], &["d*", "b*"]],
  )?;
  test.search_and_check_results_multiple_phrase_wildcards(
    &fields,
    100,
    0,
    &[&["e*", "b*"], &["t?e", "utopia"], &["d*", "b*"]],
  )?;
  test.expect_different_score_for_span_near_query_with_multi_term_subset(|test| {
    test.search_and_check_results_multiple_phrase_wildcards(
      &fields,
      100,
      0,
      &[&["e*", "b*"], &["b*", "b*"]],
    )
  })?;
  test.expect_different_score_for_span_near_query_with_multi_term_subset(|test| {
    test.search_and_check_results_multiple_phrase_wildcards(
      &fields,
      100,
      0,
      &[&["e*", "b*"], &["b*", "b*"], &["t?e", "utopia"]],
    )
  })?;
  test.search_and_check_results_multiple_phrase_wildcards(
    &fields,
    100,
    0,
    &[&["e*", "b*"], &["e*", "b*"]],
  )?;
  test.search_and_check_results_multiple_phrase_wildcards(
    &fields,
    100,
    0,
    &[&["e*", "b*"], &["t?e", "utopia"], &["e*", "b*"]],
  )?;
  test.tear_down()
}

#[test]
fn test_to_string() -> Result<()> {
  let test = TestPhraseWildcardQuery::set_up()?;
  let query = test.phrase_wildcard_query(FIELDS[0], 100, 0, true, &["t?e", "b*", "e*"])?;
  assert_eq!("phraseWildcard(title:\"t?e b* e*\")", query.to_string("")?);

  let query = test.phrase_wildcard_query(FIELDS[0], 100, 1, true, &["t?e", "utopia", "e*"])?;
  assert_eq!(
    "phraseWildcard(\"t?e utopia e*\"~1)",
    query.to_string(FIELDS[0])?
  );

  let query = test.phrase_wildcard_query(FIELDS[0], 100, 1, true, &["t?e", "b*", "b*"])?;
  assert_eq!(
    "phraseWildcard(\"t?e b* b*\"~1)",
    query.to_string(FIELDS[0])?
  );
  test.tear_down()
}

#[test]
fn test_explain() -> Result<()> {
  let test = TestPhraseWildcardQuery::set_up()?;
  let query = test.phrase_wildcard_query(FIELDS[0], 100, 0, true, &["t?e", "b*", "b*"])?;

  // Verify the standard way to get the query explanation.
  for score_doc in test.searcher.search(query.clone(), MAX_DOCS)?.score_docs {
    let explanation = test.searcher.explain(query.clone(), score_doc.doc)?;
    assert!(explanation.get_value().to_f64().unwrap() > 0.0);
    assert!(
      explanation
        .get_description()
        .starts_with("weight(phraseWildcard(title:\"t?e b* b*\")"),
      "Unexpected explanation {:?}",
      explanation.get_description()
    );
  }

  // Requesting a scorer twice on the same weight is unusual. Check that explain
  // still scores correctly after the first scorer has been consumed.
  let mut result_count = 0;
  let weight = query.create_weight(&test.searcher, &ScoreMode::TopScores, 1.0)?;
  for leaf in test.searcher.get_leaf_contexts()? {
    if let Some(mut scorer) = weight.scorer(leaf, &test.searcher)? {
      while scorer.next_doc()? != NO_MORE_DOCS {
        result_count += 1;
      }
    }
  }
  assert_eq!(1, result_count);

  let mut explanation_with_non_null_score_count = 0;
  for leaf in test.searcher.get_leaf_contexts()? {
    let explanation = weight.explain(leaf, 1, &test.searcher)?;
    if explanation.get_value().to_f64().unwrap() > 0.0 {
      explanation_with_non_null_score_count += 1;
    }
  }
  assert_eq!(1, explanation_with_non_null_score_count);
  test.tear_down()
}

impl TestPhraseWildcardQuery {
  /// When the expansions of one multi-term are a subset of the other's (e.g. `tim*` and `t*`),
  /// we expect [PhraseWildcardQuery] and [MultiPhraseQuery] to agree on scores.
  /// [SpanNearQuery] can assign different scores.
  fn expect_different_score_for_span_near_query_with_multi_term_subset<F>(
    &mut self,
    run: F,
  ) -> Result<()>
  where
    F: FnOnce(&mut Self) -> Result<()>,
  {
    self.different_score_expected_for_span_near_query = true;
    let result = run(self);
    self.different_score_expected_for_span_near_query = false;
    result
  }

  /// Compares [PhraseWildcardQuery] to both [MultiPhraseQuery] and [SpanNearQuery].
  fn search_and_check_results(
    &self,
    field: &str,
    max_expansions: i32,
    terms: &[&str],
  ) -> Result<()> {
    for slop in 0..=1 {
      self.search_and_check_results_with_options(field, max_expansions, slop, false, terms)?;
      self.search_and_check_results_with_options(field, max_expansions, slop, true, terms)?;
    }
    Ok(())
  }

  fn search_and_check_results_with_options(
    &self,
    field: &str,
    max_expansions: i32,
    slop: i32,
    segment_optimization_enabled: bool,
    terms: &[&str],
  ) -> Result<()> {
    self.search_and_check_same_results(
      self
        .phrase_wildcard_query(
          field,
          max_expansions,
          slop,
          segment_optimization_enabled,
          terms,
        )?
        .into(),
      self
        .multi_phrase_query(field, max_expansions, slop, terms)?
        .into(),
      Self::span_near_query(field, slop, terms)?.into(),
      segment_optimization_enabled,
    )
  }

  fn search_and_check_results_multiple_phrase_wildcards(
    &mut self,
    fields: &[&str],
    max_expansions: i32,
    slop: i32,
    multi_phrase_terms: &[&[&str]],
  ) -> Result<()> {
    self.search_and_check_results_multiple_phrase_wildcards_with_options(
      fields,
      max_expansions,
      slop,
      false,
      multi_phrase_terms,
    )?;
    self.search_and_check_results_multiple_phrase_wildcards_with_options(
      fields,
      max_expansions,
      slop,
      true,
      multi_phrase_terms,
    )
  }

  fn search_and_check_results_multiple_phrase_wildcards_with_options(
    &mut self,
    fields: &[&str],
    max_expansions: i32,
    slop: i32,
    segment_optimization_enabled: bool,
    multi_phrase_terms: &[&[&str]],
  ) -> Result<()> {
    let mut phrase_wildcard_query_builder = BooleanQueryBuilder::new();
    let mut multi_phrase_query_builder = BooleanQueryBuilder::new();
    let mut span_near_query_builder = BooleanQueryBuilder::new();
    for terms in multi_phrase_terms {
      let occur = if self.random.random() {
        Occur::Must
      } else {
        Occur::Should
      };
      phrase_wildcard_query_builder.add(
        Self::dis_max_query(self.phrase_wildcard_queries(
          fields,
          max_expansions,
          slop,
          segment_optimization_enabled,
          terms,
        )?)?,
        occur,
      )?;
      multi_phrase_query_builder.add(
        Self::dis_max_query(self.multi_phrase_queries(fields, max_expansions, slop, terms)?)?,
        occur,
      )?;
      span_near_query_builder.add(
        Self::dis_max_query(Self::span_near_queries(fields, slop, terms)?)?,
        occur,
      )?;
    }
    self.search_and_check_same_results(
      phrase_wildcard_query_builder.build().into(),
      multi_phrase_query_builder.build().into(),
      span_near_query_builder.build().into(),
      segment_optimization_enabled,
    )
  }

  fn dis_max_query(disjuncts: Vec<Query>) -> Result<DisjunctionMaxQuery> {
    DisjunctionMaxQuery::new(disjuncts, 0.1)
  }

  fn phrase_wildcard_queries(
    &self,
    fields: &[&str],
    max_expansions: i32,
    slop: i32,
    segment_optimization_enabled: bool,
    terms: &[&str],
  ) -> Result<Vec<Query>> {
    fields
      .iter()
      .map(|field| {
        self
          .phrase_wildcard_query(
            field,
            max_expansions,
            slop,
            segment_optimization_enabled,
            terms,
          )
          .map(Query::from)
      })
      .collect()
  }

  fn multi_phrase_queries(
    &self,
    fields: &[&str],
    max_expansions: i32,
    slop: i32,
    terms: &[&str],
  ) -> Result<Vec<Query>> {
    fields
      .iter()
      .map(|field| {
        self
          .multi_phrase_query(field, max_expansions, slop, terms)
          .map(Query::from)
      })
      .collect()
  }

  fn span_near_queries(fields: &[&str], slop: i32, terms: &[&str]) -> Result<Vec<Query>> {
    fields
      .iter()
      .map(|field| Self::span_near_query(field, slop, terms).map(Query::from))
      .collect()
  }

  fn search_and_check_same_results(
    &self,
    test_query: Query,
    multi_phrase_query: Query,
    span_near_query: Query,
    segment_optimization_enabled: bool,
  ) -> Result<()> {
    // Compare with MultiPhraseQuery. Segment optimization can change scores, so compare scores
    // only when it is disabled. The ranking usually stays the same, but we only
    // check the set of matching documents when scores can differ.
    let same_score_expected = !segment_optimization_enabled;
    self.search_and_check_same_results_with_reference(
      test_query.clone(),
      multi_phrase_query,
      same_score_expected,
    )?;

    // Clear the counters so they describe only the last execution of the test query.
    self.assert_counters()?.clear();
    // Compare with SpanNearQuery.
    let same_score_expected =
      !segment_optimization_enabled && !self.different_score_expected_for_span_near_query;
    self.search_and_check_same_results_with_reference(
      test_query,
      span_near_query,
      same_score_expected,
    )
  }

  fn search_and_check_same_results_with_reference(
    &self,
    test_query: Query,
    reference_query: Query,
    compare_scores: bool,
  ) -> Result<()> {
    let test_results = self.searcher.search(test_query, MAX_DOCS)?.score_docs;
    // Searching consumes the query, so keep its name for assertion diagnostics.
    let reference = reference_query.name();
    let reference_results = self.searcher.search(reference_query, MAX_DOCS)?.score_docs;
    assert_eq!(
      reference_results.len(),
      test_results.len(),
      "Number of results differs from {reference}"
    );
    if compare_scores {
      for (index, (test_result, reference_result)) in
        test_results.iter().zip(&reference_results).enumerate()
      {
        assert!(
          Self::equals(test_result, reference_result),
          "Result {index} differs from {reference}\ntest_results={test_results:?}\nreference_results={reference_results:?}"
        );
      }
    } else {
      let test_result_doc_ids: HashSet<_> =
        test_results.iter().map(|score_doc| score_doc.doc).collect();
      let reference_result_doc_ids: HashSet<_> = reference_results
        .iter()
        .map(|score_doc| score_doc.doc)
        .collect();
      assert_eq!(
        reference_result_doc_ids, test_result_doc_ids,
        "Results differ from {reference} ignoring scores\ntest_results={test_results:?}\nreference_results={reference_results:?}"
      );
    }
    Ok(())
  }

  fn phrase_wildcard_query(
    &self,
    field: &str,
    max_expansions: i32,
    slop: i32,
    segment_optimization_enabled: bool,
    terms: &[&str],
  ) -> Result<PhraseWildcardQuery> {
    let mut builder = self.create_phrase_wildcard_query_builder(
      field,
      max_expansions,
      segment_optimization_enabled,
    );
    builder.set_slop(slop)?;
    for term in terms {
      if term.contains(['*', '?']) {
        builder.add_multi_term(WildcardQuery::new(Term::from_text(field, term))?)?;
      } else {
        builder.add_term_bytes(BytesRef::<Vec<u8>>::from_string(term))?;
      }
    }
    Ok(builder.build())
  }

  fn create_phrase_wildcard_query_builder(
    &self,
    field: &str,
    max_expansions: i32,
    segment_optimization_enabled: bool,
  ) -> PhraseWildcardQueryBuilder {
    PhraseWildcardQueryBuilder::with_segment_optimization(
      field,
      max_expansions,
      segment_optimization_enabled,
    )
  }

  fn span_near_query(field: &str, slop: i32, terms: &[&str]) -> Result<SpanNearQuery> {
    let clauses = terms
      .iter()
      .map(|term| {
        let clause = Term::from_text(field, term);
        if term.contains(['*', '?']) {
          Ok(SpanMultiTermQueryWrapper::new(WildcardQuery::new(clause)?).into())
        } else {
          Ok(SpanTermQuery::new(clause).into())
        }
      })
      .collect::<Result<Vec<SpanQueryEnum>>>()?;
    SpanNearQuery::new(clauses, slop, true)
  }

  fn multi_phrase_query(
    &self,
    field: &str,
    max_expansions: i32,
    slop: i32,
    terms: &[&str],
  ) -> Result<MultiPhraseQuery> {
    let mut builder = MultiPhraseQueryBuilder::new();
    builder.set_slop(slop)?;
    for term in terms {
      if term.contains(['*', '?']) {
        let expansions = self.expand_multi_term(field, term, max_expansions)?;
        if !expansions.is_empty() {
          builder.add_terms(expansions)?;
        } else {
          builder.add_term(Term::from_text(field, "non-matching-term"))?;
        }
      } else {
        builder.add_term(Term::from_text(field, term))?;
      }
    }
    Ok(builder.build())
  }

  fn expand_multi_term(
    &self,
    field: &str,
    term: &str,
    max_expansions: i32,
  ) -> Result<HashSet<Term>> {
    if max_expansions == 0 {
      return Ok(HashSet::new());
    }
    let mut expansions = HashSet::new();
    let wildcard = WildcardQuery::new(Term::from_text(field, term))?;
    'expansion: for context in (&self.reader).get_context()?.leaves()? {
      if let Some(terms) = context.reader().terms(field)? {
        let mut terms_enum = wildcard.get_terms_enum(&terms)?;
        while let Some(term) = terms_enum.next()? {
          expansions.insert(Term::new(field, term.into_owned()));
          if expansions.len() as i32 >= max_expansions {
            break 'expansion;
          }
        }
      }
    }
    Ok(expansions)
  }

  fn equals(result: &ScoreDoc, reference: &ScoreDoc) -> bool {
    // Randomization can affect the size of the score difference. Use an epsilon of 0.1
    // to keep the test stable across randomized runs.
    result.doc == reference.doc && (result.score - reference.score).abs() < 0.1
  }

  fn add_segments(writer: &RandomIndexWriter<DirEnum>, random: &mut StdRng) -> Result<()> {
    let mut field_to_type = HashMap::new();
    let mut field = |random: &mut StdRng, index, value| {
      Self::new_field(random, Self::field(index), value, &mut field_to_type)
    };
    // First segment.
    let docs = [
      Self::doc([
        field(random, 0, "time conversion")?,
        field(random, 1, "eric hawk")?,
        field(random, 2, "time travel")?,
      ]),
      Self::doc([
        field(random, 0, "the blinking books")?,
        field(random, 1, "donald ever")?,
        field(random, 2, "time travel")?,
      ]),
      Self::doc([
        field(random, 0, "the utopia experiment")?,
        field(random, 1, "dylan brief")?,
        field(random, 2, "utopia")?,
        field(random, 3, "travelling to utopiapolis")?,
      ]),
    ];
    Self::add_docs(writer, random, docs)?;
    writer.commit(random)?;

    // Second segment has no category field (index 2).
    let docs = [
      Self::doc([
        field(random, 0, "serene evasion")?,
        field(random, 1, "eric brown")?,
      ]),
      Self::doc([
        field(random, 0, "my blind experiment")?,
        field(random, 1, "eric bright")?,
      ]),
      Self::doc([field(random, 3, "two times travel")?]),
    ];
    Self::add_docs(writer, random, docs)?;
    writer.commit(random)?;
    Ok(())
  }

  fn field(index: usize) -> &'static str {
    FIELDS[index]
  }

  fn add_docs<const N: usize>(
    writer: &RandomIndexWriter<DirEnum>,
    random: &mut StdRng,
    docs: [Document; N],
  ) -> Result<()> {
    writer.add_documents(random, docs)?;
    Ok(())
  }

  fn doc<const N: usize>(fields: [Field; N]) -> Document {
    let mut doc = Document::new();
    for field in fields {
      doc.add(field);
    }
    doc
  }

  fn new_field(
    random: &mut StdRng,
    field: &str,
    field_value: &str,
    field_to_type: &mut HashMap<String, FieldType>,
  ) -> Result<Field> {
    new_text_field(random, field, field_value, Store::No, field_to_type)
  }

  fn assert_counters(&self) -> Result<AssertCounters> {
    // The expected counters assume two segments. If randomization creates a different
    // number of segments, skip the counter assertions.
    if (&self.reader).get_context()?.leaves()?.len() == 2 {
      Ok(AssertCounters::Verify)
    } else {
      Ok(AssertCounters::NoOp)
    }
  }
}

/// Fluent assertions for [TestCounters].
enum AssertCounters {
  Verify,
  NoOp,
}

impl AssertCounters {
  fn single_term_analysis(&self, expected_count: i64) -> &Self {
    if matches!(self, Self::Verify) {
      assert_eq!(
        expected_count,
        TestCounters::get().single_term_analysis_count
      );
    }
    self
  }

  fn multi_term_analysis(&self, expected_count: i64) -> &Self {
    if matches!(self, Self::Verify) {
      assert_eq!(
        expected_count,
        TestCounters::get().multi_term_analysis_count
      );
    }
    self
  }

  fn segment_use(&self, expected_count: i64) -> &Self {
    if matches!(self, Self::Verify) {
      assert_eq!(expected_count, TestCounters::get().segment_use_count);
    }
    self
  }

  fn segment_skip(&self, expected_count: i64) -> &Self {
    if matches!(self, Self::Verify) {
      assert_eq!(expected_count, TestCounters::get().segment_skip_count);
    }
    self
  }

  fn query_early_stop(&self, expected_count: i64) -> &Self {
    if matches!(self, Self::Verify) {
      assert_eq!(expected_count, TestCounters::get().query_early_stop_count);
    }
    self
  }

  fn expansion(&self, expected_count: i64) -> &Self {
    if matches!(self, Self::Verify) {
      assert_eq!(expected_count, TestCounters::get().expansion_count);
    }
    self
  }

  fn clear(&self) -> &Self {
    TestCounters::clear();
    self
  }
}
