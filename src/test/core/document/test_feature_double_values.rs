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
use crate::core::document::feature_double_values_source::FeatureDoubleValuesSource;
use crate::core::document::feature_field::FeatureField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::{
  DoubleValuesSource, DoubleValuesSourceEnum, constant,
};
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_log_merge_policy_with_cfs, random,
};
use rand::RngExt;

#[allow(dead_code)] // Checks feature values and missing values across segments.
struct TestFeatureDoubleValues;

#[test]
fn test_feature() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 30.0)?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 1.0)?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 4.0)?);
  writer.add_document(&mut random, doc)?;
  writer.force_merge(&mut random, 1)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let reader_context = (&ir).get_context()?;
  assert_eq!(1, reader_context.leaves()?.len());
  let context = &reader_context.leaves()?[0];
  let values_source = FeatureField::new_double_values("field", "name");
  let mut values = values_source.get_values(context, None)?;

  assert!(values.advance_exact(0)?);
  assert_eq!(30.0, values.double_value(None)?);
  assert!(values.advance_exact(1)?);
  assert_eq!(1.0, values.double_value(None)?);
  assert!(values.advance_exact(2)?);
  assert_eq!(4.0, values.double_value(None)?);
  assert!(!values.advance_exact(3)?);
  Ok(())
}

#[test]
fn test_feature_missing() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  writer.add_document(&mut random, Document::new())?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 1.0)?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 4.0)?);
  writer.add_document(&mut random, doc)?;
  writer.force_merge(&mut random, 1)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let reader_context = (&ir).get_context()?;
  assert_eq!(1, reader_context.leaves()?.len());
  let context = &reader_context.leaves()?[0];
  let values_source = FeatureField::new_double_values("field", "name");
  let mut values = values_source.get_values(context, None)?;

  assert!(!values.advance_exact(0)?);
  assert!(values.advance_exact(1)?);
  assert_eq!(1.0, values.double_value(None)?);
  assert!(values.advance_exact(2)?);
  assert_eq!(4.0, values.double_value(None)?);
  assert!(!values.advance_exact(3)?);
  Ok(())
}

#[test]
fn test_feature_missing_field_in_segment() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  writer.add_document(&mut random, Document::new())?;
  writer.commit(&mut random)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let reader_context = (&ir).get_context()?;
  assert_eq!(1, reader_context.leaves()?.len());
  let context = &reader_context.leaves()?[0];
  let values_source = FeatureField::new_double_values("field", "name");
  let mut values = values_source.get_values(context, None)?;

  assert!(!values.advance_exact(0)?);
  assert!(!values.advance_exact(1)?);
  Ok(())
}

#[test]
fn test_feature_missing_feature_name_in_segment() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "different_name", 0.5)?);
  writer.add_document(&mut random, doc)?;
  writer.commit(&mut random)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let reader_context = (&ir).get_context()?;
  assert_eq!(1, reader_context.leaves()?.len());
  let context = &reader_context.leaves()?[0];
  let values_source = FeatureField::new_double_values("field", "name");
  let mut values = values_source.get_values(context, None)?;

  assert!(!values.advance_exact(0)?);
  assert!(!values.advance_exact(1)?);
  Ok(())
}

#[test]
fn test_feature_multiple_missing() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut config = new_index_writer_config(&mut random)?;
  let use_cfs = random.random();
  config.set_merge_policy(new_log_merge_policy_with_cfs(&mut random, use_cfs)?);
  let writer = RandomIndexWriter::with_config(&mut random, dir, config);
  writer.add_document(&mut random, Document::new())?;
  writer.add_document(&mut random, Document::new())?;
  writer.add_document(&mut random, Document::new())?;
  writer.add_document(&mut random, Document::new())?;
  writer.add_document(&mut random, Document::new())?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 1.0)?);
  writer.add_document(&mut random, doc)?;
  let mut doc = Document::new();
  doc.add(FeatureField::new("field", "name", 4.0)?);
  writer.add_document(&mut random, doc)?;
  writer.force_merge(&mut random, 1)?;
  let ir = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;

  let reader_context = (&ir).get_context()?;
  assert_eq!(1, reader_context.leaves()?.len());
  let context = &reader_context.leaves()?[0];
  let values_source = FeatureField::new_double_values("field", "name");
  let mut values = values_source.get_values(context, None)?;

  assert!(!values.advance_exact(0)?);
  assert!(!values.advance_exact(1)?);
  assert!(!values.advance_exact(2)?);
  assert!(!values.advance_exact(3)?);
  assert!(!values.advance_exact(4)?);
  assert!(values.advance_exact(5)?);
  assert_eq!(1.0, values.double_value(None)?);
  assert!(values.advance_exact(6)?);
  assert_eq!(4.0, values.double_value(None)?);
  assert!(!values.advance_exact(7)?);
  Ok(())
}

#[test]
fn test_hash_code_and_equals() {
  let values_source = FeatureDoubleValuesSource::new("test_field", "test_feature");
  let equal = FeatureDoubleValuesSource::new("test_field", "test_feature");
  let different_field = FeatureDoubleValuesSource::new("other field", "test_feature");
  let different_feature = FeatureDoubleValuesSource::new("test_field", "other_feature");
  let other_impl: DoubleValuesSourceEnum = constant(0.0).into();

  assert_eq!(values_source, equal);
  assert_eq!(
    CoreHelper::calculate_hash(&values_source),
    CoreHelper::calculate_hash(&equal)
  );
  assert_ne!(Some(&values_source), None);
  let source: DoubleValuesSourceEnum = values_source.clone().into();
  assert_ne!(source, other_impl);
  assert_ne!(
    CoreHelper::calculate_hash(&source),
    CoreHelper::calculate_hash(&other_impl)
  );
  assert_ne!(values_source, different_field);
  assert_ne!(
    CoreHelper::calculate_hash(&values_source),
    CoreHelper::calculate_hash(&different_field)
  );
  assert_ne!(values_source, different_feature);
  assert_ne!(
    CoreHelper::calculate_hash(&values_source),
    CoreHelper::calculate_hash(&different_feature)
  );
}
