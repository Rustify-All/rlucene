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
use crate::core::document::feature_field::FeatureField;
use crate::core::document::feature_field::{
  LinearFunction, LogFunction, SaturationFunction, SigmoidFunction,
};
use crate::core::document::field::{FieldBase, Store};
use crate::core::document::fields::Fields;
use crate::core::document::text_field::TextField;
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::term_vectors::TermVectors;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::search::query::QueryBase;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::bm25_similarity::BM25Similarity;
use crate::core::search::similarities_impl::similarities::SimScorer;
use crate::core::search::term_query::TermQuery;
use crate::core::search::weight::Weight;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::search::query_utils::QueryUtils;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_log_merge_policy_with_cfs, new_searcher,
  random,
};
use rand::RngExt;

#[allow(dead_code)] // for quick search
struct TestFeatureField;

/// Reproduces the precision of a feature encoded as a term frequency.
fn round(f: f32) -> f32 {
  let bits = f.to_bits() & (!0 << 15); // Discard the low 15 mantissa bits.
  f32::from_bits(bits)
}

#[test]
fn test_basics() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  let mut doc = Document::new();
  doc.add(FeatureField::new("features", "pagerank", 1.0)?);
  doc.add(FeatureField::new("features", "urlLen", 1.0)?);
  for values in [
    Some((10.0, 24.0)),
    Some((100.0, 20.0)),
    None,
    Some((1.0, 100.0)),
    Some((42.0, 23.0)),
  ] {
    let Some((rank, len)) = values else {
      writer.add_document(&mut random, Document::new())?; // Leave both features missing.
      continue;
    };
    let [Fields::Feature(pagerank), Fields::Feature(url_length)] =
      (&mut doc).into_iter().into_slice()
    else {
      panic!("expected two features")
    };
    pagerank.set_feature_value(rank)?;
    url_length.set_feature_value(1.0 / len)?;
    writer.add_document(&mut random, &mut doc)?;
  }
  writer.force_merge(&mut random, 1)?;
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;
  let context = &searcher.get_leaf_contexts()?[0];
  let field_infos = context.reader().get_field_infos()?;
  assert!(
    !field_infos
      .field_info_by_name("features")?
      .unwrap()
      .has_term_vectors()
  );
  let q = FeatureField::new_log_query("features", "pagerank", 3.0, 4.5)?;
  let w = q.create_weight(&searcher, &ScoreMode::TopScores, 2.0)?;
  let mut s = w.scorer(context, &searcher)?.unwrap();
  for (doc, value) in [(0, 10.0_f32), (1, 100.0), (3, 1.0), (4, 42.0)] {
    assert_eq!(doc, s.next_doc()?);
    assert_eq!((6.0 * f64::from(4.5_f32 + value).ln()) as f32, s.score()?);
  }
  assert_eq!(NO_MORE_DOCS, s.next_doc()?);

  let q = FeatureField::new_linear_query("features", "pagerank", 3.0)?;
  let w = q.create_weight(&searcher, &ScoreMode::TopScores, 2.0)?;
  let mut s = w.scorer(context, &searcher)?.unwrap();
  for (doc, value) in [(0, 10.0_f32), (1, 100.0), (3, 1.0), (4, 42.0)] {
    assert_eq!(doc, s.next_doc()?);
    assert_eq!(6.0 * value, s.score()?);
  }
  assert_eq!(NO_MORE_DOCS, s.next_doc()?);

  let q = FeatureField::new_saturation_query_with_pivot("features", "pagerank", 3.0, 4.5)?;
  let w = q.create_weight(&searcher, &ScoreMode::TopScores, 2.0)?;
  let mut s = w.scorer(context, &searcher)?.unwrap();
  for (doc, value) in [(0, 10.0_f32), (1, 100.0), (3, 1.0), (4, 42.0)] {
    assert_eq!(doc, s.next_doc()?);
    assert_eq!(6.0 * (1.0 - 4.5 / (4.5 + value)), s.score()?);
  }
  assert_eq!(NO_MORE_DOCS, s.next_doc()?);

  let q = FeatureField::new_sigmoid_query("features", "pagerank", 3.0, 4.5, 0.6)?;
  let w = q.create_weight(&searcher, &ScoreMode::TopScores, 2.0)?;
  let mut s = w.scorer(context, &searcher)?.unwrap();
  let k_pa = f64::from(4.5_f32).powf(f64::from(0.6_f32));
  for (doc, value) in [(0, 10.0_f32), (1, 100.0), (3, 1.0), (4, 42.0)] {
    assert_eq!(doc, s.next_doc()?);
    assert_eq!(
      (6.0 * (1.0 - k_pa / (k_pa + f64::from(value).powf(f64::from(0.6_f32))))) as f32,
      s.score()?
    );
  }
  assert_eq!(NO_MORE_DOCS, s.next_doc()?);

  let q = FeatureField::new_saturation_query_with_pivot("features", "urlLen", 3.0, 1.0 / 24.0)?;
  let w = q.create_weight(&searcher, &ScoreMode::TopScores, 2.0)?;
  let mut s = w.scorer(context, &searcher)?.unwrap();
  for (doc, value) in [(0, 24.0_f32), (1, 20.0), (3, 100.0), (4, 23.0)] {
    assert_eq!(doc, s.next_doc()?);
    assert_eq!(
      6.0 * (1.0 - (1.0 / 24.0) / (1.0 / 24.0 + round(1.0 / value))),
      s.score()?
    );
  }
  assert_eq!(NO_MORE_DOCS, s.next_doc()?);
  Ok(())
}

#[test]
fn test_explanations() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  let mut doc = Document::new();
  doc.add(FeatureField::new("features", "pagerank", 1.0)?);
  for value in [Some(10.0), Some(100.0), None, Some(1.0), Some(42.0)] {
    let Some(value) = value else {
      writer.add_document(&mut random, Document::new())?; // Omit the feature for this document.
      continue;
    };
    let Some(Fields::Feature(pagerank)) = doc.get_field_mut("features") else {
      panic!("expected pagerank")
    };
    pagerank.set_feature_value(value)?;
    writer.add_document(&mut random, &mut doc)?;
  }
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;
  // Check the unboosted query, then boosts greater than and less than one.
  for weight in [1.0, 3.0, 0.2] {
    QueryUtils::check_from_searcher(
      &mut random,
      FeatureField::new_log_query("features", "pagerank", weight, 4.5)?,
      &searcher,
    )?;
    QueryUtils::check_from_searcher(
      &mut random,
      FeatureField::new_linear_query("features", "pagerank", weight)?,
      &searcher,
    )?;
    QueryUtils::check_from_searcher(
      &mut random,
      FeatureField::new_saturation_query_with_pivot("features", "pagerank", weight, 12.0)?,
      &searcher,
    )?;
    QueryUtils::check_from_searcher(
      &mut random,
      FeatureField::new_sigmoid_query("features", "pagerank", weight, 12.0, 0.6)?,
      &searcher,
    )?;
  }
  Ok(())
}

#[test]
fn test_log_sim_scorer() {
  do_test_sim_scorer(LogFunction::new(4.5).scorer(3.0));
}

#[test]
fn test_linear_sim_scorer() {
  do_test_sim_scorer(LinearFunction.scorer(1.0));
}

#[test]
fn test_satu_sim_scorer() -> Result<()> {
  do_test_sim_scorer(SaturationFunction::new("foo", "bar", Some(20.0)).scorer(3.0)?);
  Ok(())
}

#[test]
fn test_sigm_sim_scorer() {
  do_test_sim_scorer(SigmoidFunction::new(20.0, 0.6).scorer(3.0));
}

fn do_test_sim_scorer<S: SimScorer>(s: S) {
  let max_score = s.score(f32::MAX, 1);
  assert!(max_score.is_finite()); // Scoring the largest input must give a finite upper bound.
  // Check monotonicity for frequencies 1 through 65,535 at a fixed norm.
  for freq in 2..65536 {
    assert!(s.score((freq - 1) as f32, 1) <= s.score(freq as f32, 1));
  }
  assert!(s.score(65535.0, 1) <= max_score);
}

#[test]
fn test_compute_pivot_feature_value() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let config = new_index_writer_config(&mut random)?;
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);

  // Even an empty index must yield a finite, positive pivot.
  let reader = writer.get_reader(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;
  let pivot = FeatureField::compute_pivot_feature_value(&searcher, "features", "pagerank")?;
  assert!(pivot.is_finite());
  assert!(pivot > 0.0);
  drop(searcher);
  let mut doc = Document::new();
  doc.add(FeatureField::new("features", "pagerank", 1.0)?);
  for value in [Some(10.0), Some(100.0), None, Some(1.0), Some(42.0)] {
    let Some(value) = value else {
      writer.add_document(&mut random, Document::new())?; // Exclude this document from the pivot.
      continue;
    };
    let Some(Fields::Feature(pagerank)) = doc.get_field_mut("features") else {
      panic!("expected pagerank")
    };
    pagerank.set_feature_value(value)?;
    writer.add_document(&mut random, &mut doc)?;
  }
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;
  let pivot = FeatureField::compute_pivot_feature_value(&searcher, "features", "pagerank")?;
  let expected = 42000_f64.powf(1.0 / 4.0); // Geometric mean of 10, 100, 1 and 42.
  assert!((expected - f64::from(pivot)).abs() <= 0.1);
  Ok(())
}

#[test]
fn test_demo() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  let mut doc = Document::new();
  doc.add(FeatureField::new("features", "pagerank", 1.0)?);
  doc.add(TextField::from_string("body", "", Store::No)?);
  for (value, text) in [
    (10.0, "Apache Lucene"),
    (1000.0, "Apache Web HTTP server"),
    (1.0, "Lucene is a search engine"),
    (42.0, "Lucene in the sky with diamonds"),
  ] {
    let [Fields::Feature(pagerank), Fields::Text(body)] = (&mut doc).into_iter().into_slice()
    else {
      panic!("expected pagerank and body")
    };
    pagerank.set_feature_value(value)?;
    body.set_string_value(text)?;
    writer.add_document(&mut random, &mut doc)?;
  }
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  // If you change the example below, update the FeatureField documentation too.
  let mut searcher = new_searcher(&mut random, reader)?;
  searcher.set_similarity(BM25Similarity::new()?);
  let mut builder = Builder::new();
  builder.add(
    TermQuery::new(Term::from_text("body", "apache")),
    Occur::Should,
  )?;
  builder.add(
    TermQuery::new(Term::from_text("body", "lucene")),
    Occur::Should,
  )?;
  let query = builder.build();
  let boost = FeatureField::new_saturation_query("features", "pagerank")?;
  let mut builder = Builder::new();
  builder.add(query, Occur::Must)?;
  builder.add(boost, Occur::Should)?;
  let boosted_query = builder.build();
  let top_docs = searcher.search(boosted_query, 10)?;
  assert_eq!(4, top_docs.score_docs.len());
  for (hit, doc) in top_docs.score_docs.iter().zip([1, 0, 3, 2]) {
    assert_eq!(doc, hit.doc);
  }
  Ok(())
}

#[test]
fn test_basics_non_scoring_case() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  let mut doc = Document::new();
  doc.add(FeatureField::new("features", "pagerank", 1.0)?);
  doc.add(FeatureField::new("features", "urlLen", 1.0)?);
  for values in [
    Some((10.0, 24.0)),
    Some((100.0, 20.0)),
    None,
    Some((1.0, 100.0)),
    Some((42.0, 23.0)),
  ] {
    let Some((rank, len)) = values else {
      writer.add_document(&mut random, Document::new())?; // Leave both features missing.
      continue;
    };
    let [Fields::Feature(pagerank), Fields::Feature(url_length)] =
      (&mut doc).into_iter().into_slice()
    else {
      panic!("expected two features")
    };
    pagerank.set_feature_value(rank)?;
    url_length.set_feature_value(1.0 / len)?;
    writer.add_document(&mut random, &mut doc)?;
  }
  let mut features = doc.into_iter();
  let pagerank = features.next().unwrap();
  let url_length = features.next().unwrap();
  let mut url_len_doc = Document::new();
  url_len_doc.add(url_length);
  writer.add_document(&mut random, url_len_doc)?;
  let mut page_rank_doc = Document::new();
  page_rank_doc.add(pagerank);
  writer.add_document(&mut random, page_rank_doc)?;
  writer.force_merge(&mut random, 1)?;
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;
  let context = &searcher.get_leaf_contexts()?[0];
  for (feature, docs) in [("pagerank", [0, 1, 3, 4, 6]), ("urlLen", [0, 1, 3, 4, 5])] {
    for q in [
      FeatureField::new_log_query("features", feature, 3.0, 4.5)?,
      FeatureField::new_linear_query("features", feature, 2.0)?,
      FeatureField::new_saturation_query_with_pivot("features", feature, 3.0, 4.5)?,
      FeatureField::new_sigmoid_query("features", feature, 3.0, 4.5, 0.6)?,
    ] {
      let w = q.create_weight(&searcher, &ScoreMode::CompleteNoScores, 1.0)?;
      let mut s = w.scorer(context, &searcher)?.unwrap();
      for doc in docs {
        assert_eq!(doc, s.next_doc()?);
      }
      assert_eq!(NO_MORE_DOCS, s.next_doc()?);
    }
  }
  Ok(())
}

#[test]
fn test_store_term_vectors() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  let mut doc = Document::new();
  let pagerank = FeatureField::with_store_term_vectors("features", "pagerank", 1.0, true)?;
  let url_length = FeatureField::with_store_term_vectors("features", "urlLen", 1.0, true)?;
  doc.add(pagerank);
  doc.add(url_length);

  let [Fields::Feature(pagerank), Fields::Feature(url_length)] =
    (&mut doc).into_iter().into_slice()
  else {
    panic!("expected the pagerank and urlLen features");
  };
  pagerank.set_feature_value(10.0)?;
  url_length.set_feature_value(0.5)?;
  writer.add_document(&mut random, &mut doc)?;

  writer.add_document(&mut random, Document::new())?; // Leave a gap between the two documents with term vectors.

  let [Fields::Feature(pagerank), Fields::Feature(url_length)] =
    (&mut doc).into_iter().into_slice()
  else {
    panic!("expected the pagerank and urlLen features");
  };
  pagerank.set_feature_value(42.0)?;
  url_length.set_feature_value(1.5)?;
  writer.add_document(&mut random, &mut doc)?;

  doc.clear();
  let invalid = FeatureField::with_store_term_vectors("features", "pagerank", 1.0, false)?;
  doc.add(invalid);
  let exc = writer.add_document(&mut random, doc).unwrap_err();
  let message = exc.to_string();
  assert!(
    message.contains("store term vector") || message.contains("storeTermVector"),
    "{message}"
  );

  writer.force_merge(&mut random, 1)?;
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let searcher = new_searcher(&mut random, reader)?;
  let context = &searcher.get_leaf_contexts()?[0];
  let field_infos = context.reader().get_field_infos()?;
  let field_info = field_infos.field_info_by_name("features")?.unwrap();
  assert!(field_info.has_term_vectors());

  let terms = context
    .reader()
    .term_vectors()?
    .get_field_terms(0, "features")?
    .unwrap();
  let mut terms_enum = terms.iterator()?;
  assert_eq!(b"pagerank", terms_enum.next()?.unwrap().as_bytes());
  let mut postings = terms_enum.postings(None)?;
  assert_eq!(0, postings.next_doc()?);
  assert_eq!(
    10.0,
    FeatureField::decode_feature_value(postings.freq()? as f32)
  );
  assert_eq!(NO_MORE_DOCS, postings.next_doc()?);

  assert_eq!(b"urlLen", terms_enum.next()?.unwrap().as_bytes());
  postings = terms_enum.postings(Some(postings))?;
  assert_eq!(0, postings.next_doc()?);
  assert_eq!(
    0.5,
    FeatureField::decode_feature_value(postings.freq()? as f32)
  );
  assert_eq!(NO_MORE_DOCS, postings.next_doc()?);

  let terms = context
    .reader()
    .term_vectors()?
    .get_field_terms(1, "features")?;
  assert!(terms.is_none());

  let terms = context
    .reader()
    .term_vectors()?
    .get_field_terms(2, "features")?
    .unwrap();
  let mut terms_enum = terms.iterator()?;
  assert_eq!(b"pagerank", terms_enum.next()?.unwrap().as_bytes());
  postings = terms_enum.postings(Some(postings))?;
  assert_eq!(0, postings.next_doc()?);
  assert_eq!(
    42.0,
    FeatureField::decode_feature_value(postings.freq()? as f32)
  );
  assert_eq!(NO_MORE_DOCS, postings.next_doc()?);

  assert_eq!(b"urlLen", terms_enum.next()?.unwrap().as_bytes());
  postings = terms_enum.postings(None)?;
  assert_eq!(0, postings.next_doc()?);
  assert_eq!(
    1.5,
    FeatureField::decode_feature_value(postings.freq()? as f32)
  );
  assert_eq!(NO_MORE_DOCS, postings.next_doc()?);
  Ok(())
}
