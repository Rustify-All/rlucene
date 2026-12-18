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
use crate::core::document::fields::Fields;
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term_vectors::TermVectors;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_log_merge_policy_with_cfs, new_searcher,
  random,
};
use rand::RngExt;

#[allow(dead_code)] // for quick search
struct TestFeatureField;

#[test]
#[ignore = "requires FeatureQuery and the four FeatureField scoring functions"]
fn test_basics() {}

#[test]
#[ignore = "requires FeatureQuery and the four FeatureField scoring functions"]
fn test_explanations() {}

#[test]
#[ignore = "requires LogFunction"]
fn test_log_sim_scorer() {}

#[test]
#[ignore = "requires LinearFunction"]
fn test_linear_sim_scorer() {}

#[test]
#[ignore = "requires SaturationFunction"]
fn test_satu_sim_scorer() {}

#[test]
#[ignore = "requires SigmoidFunction"]
fn test_sigm_sim_scorer() {}

#[test]
#[ignore = "requires FeatureField::compute_pivot_feature_value"]
fn test_compute_pivot_feature_value() {}

#[test]
#[ignore = "requires FeatureField::new_saturation_query"]
fn test_demo() {}

#[test]
#[ignore = "requires FeatureQuery and the four FeatureField scoring functions"]
fn test_basics_non_scoring_case() {}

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

  writer.add_document(&mut random, Document::new())?; // gap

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
  assert!(exc.to_string().contains("store term vector"), "{exc}");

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
