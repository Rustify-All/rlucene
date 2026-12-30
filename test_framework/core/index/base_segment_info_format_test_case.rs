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
use crate::core::store::IO_CONTEXT_DEFAULT;
use crate::test_framework::core::util::lucene_test_case::{
  at_least, new_directory_shared, new_mock_directory, random,
};
use std::collections::{HashMap, HashSet};
use std::io::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use num_bigint::BigInt;
use rand::Rng;
use rand::RngExt;

use crate::core::codecs::Codec;
use crate::core::codecs::segment_info_format::SegmentInfoFormat;
use crate::core::document::document::Document;
use crate::core::document::stored_field::StoredField;
use crate::core::index::IndexFileNames;
use crate::core::index::index_writer::MAX_DOCS;

use crate::core::index::segment_info::SegmentInfo;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{MissingValueEnum, SortField, SortFieldType, SortFiledBase};
use crate::core::search::sort_field_enum::SortFieldEnum;
use crate::core::search::sorted_numeric_sort_field::SortedNumericSortField;
use crate::core::search::sorted_set_sort_field::SortedSetSortField;

use crate::core::store::directory::Directory;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::{StringHelper, Version};
use crate::test_framework::core::index::base_index_file_format_test_case::{
  BaseIndexFileFormatTestCase, BaseIndexFileFormatTestCaseDefaults,
};
use crate::test_framework::core::store::mock_directory_wrapper::{
  Failure, FakeIOException, MockDirectoryWrapper,
};
use crate::test_framework::core::util::failure_context::{FailureContext, FailurePoint};
use crate::test_framework::core::util::test_util::TestUtil;

pub struct BaseSegmentInfoFormatTestCaseDefaults;

/// Shared tests focused on the segment information format. They aim to catch format
/// defects in isolation. If a format passes here but fails elsewhere because of
/// its segment information implementation, extend this suite to cover that case.
pub trait BaseSegmentInfoFormatTestCase:
  BaseIndexFileFormatTestCase<Defaults = BaseSegmentInfoFormatTestCaseDefaults>
{
  /// Test files map
  fn test_files<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let dir = new_directory_shared(random)?;
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;
    let mut info = SegmentInfo::new(
      dir.clone(),
      Option::from(self.get_versions()[0].clone()),
      Option::from(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      HashMap::new(),
      id,
      HashMap::new(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;
    codec
      .segment_info_format()
      .write(dir.as_ref(), &mut info, io_context)?;
    let info2 = codec
      .segment_info_format()
      .read(dir.clone(), "_123", &id, io_context)?;
    assert_eq!(*info.files()?, *info2.files()?);
    dir.as_ref().close()?;
    Ok(())
  }
  fn test_has_blocks<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    assert!(self.supports_has_blocks());
    let dir = new_directory_shared(random)?;
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let has_blocks = random.random_bool(0.5);
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;
    let mut info = SegmentInfo::new(
      dir.clone(),
      Option::from(self.get_versions()[0].clone()),
      Option::from(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      has_blocks,
      Some(codec.clone()),
      HashMap::new(),
      id,
      HashMap::new(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;
    codec
      .segment_info_format()
      .write(dir.as_ref(), &mut info, io_context)?;
    let info2 = codec
      .segment_info_format()
      .read(dir.clone(), "_123", &id, io_context)?;
    assert_eq!(info.get_has_blocks(), info2.get_has_blocks());
    dir.as_ref().close()?;
    Ok(())
  }

  /// Tests SI writer adds itself to files...
  fn test_adds_self_to_files<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let dir = new_directory_shared(random)?;
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;

    let mut info = SegmentInfo::new(
      dir.clone(),
      Option::from(self.get_versions()[0].clone()),
      Option::from(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      HashMap::new(),
      id,
      HashMap::new(),
      None,
    )?;
    let original_files: HashSet<String> = ["_123.a".to_string()].into_iter().collect();
    info.set_files(&original_files)?;
    codec
      .segment_info_format()
      .write(dir.as_ref(), &mut info, io_context)?;
    let modified_files = info.files()?;
    assert!(modified_files.is_superset(&original_files));
    assert!(
      modified_files.len() > original_files.len(),
      "did you forget to add yourself to files()"
    );
    let info2 = codec
      .segment_info_format()
      .read(dir.clone(), "_123", &id, io_context)?;
    assert_eq!(*info.files()?, *info2.files()?);
    // The shared reference returned by files prevents callers from modifying the set.
    dir.as_ref().close()?;
    Ok(())
  }
  /// Test diagnostics map
  fn test_diagnostics<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let dir = new_directory_shared(random)?;
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let mut diagnostics: HashMap<String, String> = HashMap::new();
    diagnostics.insert("key1".to_string(), "value1".to_string());
    diagnostics.insert("key2".to_string(), "value2".to_string());
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;

    let mut info = SegmentInfo::new(
      dir.clone(),
      Option::from(self.get_versions()[0].clone()),
      Option::from(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      diagnostics.clone(),
      id,
      HashMap::new(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;
    codec
      .segment_info_format()
      .write(dir.as_ref(), &mut info, io_context)?;
    let info2 = codec
      .segment_info_format()
      .read(dir.clone(), "_123", &id, io_context)?;
    assert_eq!(diagnostics, *info2.get_diagnostics());
    // The diagnostics map is exposed through a shared reference, so callers cannot modify it.
    dir.as_ref().close()?;
    Ok(())
  }
  /// Test attributes map
  fn test_attributes<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let dir = new_directory_shared(random)?;
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let mut attributes: HashMap<String, String> = HashMap::new();
    attributes.insert("key1".to_string(), "value1".to_string());
    attributes.insert("key2".to_string(), "value2".to_string());
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;

    let mut info = SegmentInfo::new(
      dir.clone(),
      Option::from(self.get_versions()[0].clone()),
      Option::from(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      HashMap::new(),
      id,
      attributes.clone(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;
    codec
      .segment_info_format()
      .write(dir.as_ref(), &mut info, io_context)?;
    let info2 = codec
      .segment_info_format()
      .read(dir.clone(), "_123", &id, io_context)?;
    assert_eq!(attributes, *info2.get_attributes()?);
    // The attributes map is read-only through the shared reference returned by get_attributes.

    dir.as_ref().close()?;
    Ok(())
  }

  /// Test unique ID
  fn test_unique_id<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let dir = new_directory_shared(random)?;
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;

    let mut info = SegmentInfo::new(
      dir.clone(),
      Option::from(self.get_versions()[0].clone()),
      Option::from(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      HashMap::new(),
      id,
      HashMap::new(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;
    codec
      .segment_info_format()
      .write(dir.as_ref(), &mut info, io_context)?;
    let info2 = codec
      .segment_info_format()
      .read(dir.clone(), "_123", &id, io_context)?;
    assert_eq!(id, info2.get_id().as_slice());

    dir.as_ref().close()?;
    Ok(())
  }
  /// Test versions
  fn test_versions<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let codec = self.get_codec()?;
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;

    for version in self.get_versions() {
      for min_version_opt in [Some(version.clone()), None] {
        let dir = new_directory_shared(random)?;
        let id = StringHelper::random_id();
        let mut info = SegmentInfo::new(
          dir.clone(),
          Some(version.clone()),
          min_version_opt.clone(),
          "_123",
          1,
          false,
          false,
          Some(codec.clone()),
          HashMap::new(),
          id,
          HashMap::new(),
          None,
        )?;
        info.set_files(HashSet::<String>::new())?;
        codec
          .segment_info_format()
          .write(dir.as_ref(), &mut info, io_context)?;
        let info2 = codec
          .segment_info_format()
          .read(dir.clone(), "_123", &id, io_context)?;
        assert!(info2.get_version_ref().is_some());
        assert_eq!(*info2.get_version_ref().unwrap(), version.clone());
        if self.supports_min_version() {
          match min_version_opt {
            Some(min_version) => {
              assert_eq!(*info2.get_min_version_ref().unwrap(), min_version);
            },
            None => {
              assert_eq!(info2.get_min_version_ref(), None);
            },
          }
        } else {
          assert_eq!(info2.get_min_version_ref(), None);
        }
        dir.as_ref().close()?;
      }
    }

    Ok(())
  }

  fn random_index_sort_field<R>(random: &mut R) -> Result<Option<SortFieldEnum>>
  where
    R: Rng + ?Sized,
  {
    let reversed = random.random_bool(0.5);
    let case = random.random_range(0..10);
    match case {
      0 => {
        let mut sort_field = SortField::with_reverse(
          Some(TestUtil::random_simple_string(random)),
          SortFieldType::Int,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(random.random::<i32>())?;
        }
        Ok(Some(sort_field.into()))
      },
      1 => {
        let mut sort_field = SortedNumericSortField::with_reverse(
          TestUtil::random_simple_string(random),
          SortFieldType::Int,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(random.random::<i32>())?;
        }
        Ok(Some(sort_field.into()))
      },
      2 => {
        let mut sort_field = SortField::with_reverse(
          Some(TestUtil::random_simple_string(random)),
          SortFieldType::Long,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(random.random::<i64>())?;
        }
        Ok(Some(sort_field.into()))
      },
      3 => {
        let mut sort_field = SortedNumericSortField::with_reverse(
          TestUtil::random_simple_string(random),
          SortFieldType::Long,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(random.random::<i64>())?;
        }
        Ok(Some(sort_field.into()))
      },
      4 => {
        let mut sort_field = SortField::with_reverse(
          Some(TestUtil::random_simple_string(random)),
          SortFieldType::Float,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(random.random::<f32>())?;
        }
        Ok(Some(sort_field.into()))
      },
      5 => {
        let mut sort_field = SortedNumericSortField::with_reverse(
          TestUtil::random_simple_string(random),
          SortFieldType::Float,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(random.random::<f32>())?;
        }
        Ok(Some(sort_field.into()))
      },
      6 => {
        let mut sort_field = SortField::with_reverse(
          Some(TestUtil::random_simple_string(random)),
          SortFieldType::Double,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(random.random::<f64>())?;
        }
        Ok(Some(sort_field.into()))
      },
      7 => {
        let mut sort_field = SortedNumericSortField::with_reverse(
          TestUtil::random_simple_string(random),
          SortFieldType::Double,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(random.random::<f64>())?;
        }
        Ok(Some(sort_field.into()))
      },
      8 => {
        let mut sort_field = SortField::with_reverse(
          Some(TestUtil::random_simple_string(random)),
          SortFieldType::String,
          reversed,
        )?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(MissingValueEnum::StringLast)?;
        }
        Ok(Some(sort_field.into()))
      },
      9 => {
        let mut sort_field =
          SortedSetSortField::new(TestUtil::random_simple_string(random), reversed)?;
        if random.random_bool(0.5) {
          sort_field.set_missing_value(MissingValueEnum::StringLast)?;
        }
        Ok(Some(sort_field.into()))
      },
      _ => Ok(None),
    }
  }
  /// Test sort
  fn test_sort<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    assert!(
      self.supports_index_sort(),
      "test requires a codec that can read/write index sort"
    );
    let codec = self.get_codec()?;
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;

    let iters = at_least(random, 5);
    for i in 0..iters {
      let sort = if i == 0 {
        None
      } else {
        let num_sort_fields = TestUtil::next_int(random, 1, 3);
        let mut sort_fields = Vec::new();
        for _ in 0..num_sort_fields {
          if let Some(sort_field) = Self::random_index_sort_field(random)? {
            sort_fields.push(sort_field);
          }
        }
        Some(Arc::new(Sort::with_fields(sort_fields)?))
      };
      let sort_clone = sort.clone();
      let dir = new_directory_shared(random)?;
      let id = StringHelper::random_id();
      let mut info = SegmentInfo::new(
        dir.clone(),
        Some(self.get_versions()[0].clone()),
        Some(self.get_versions()[0].clone()),
        "_123",
        1,
        false,
        false,
        Some(codec.clone()),
        HashMap::new(),
        id,
        HashMap::new(),
        sort,
      )?;
      info.set_files(HashSet::<String>::new())?;
      codec
        .segment_info_format()
        .write(dir.as_ref(), &mut info, io_context)?;
      let info2 = codec
        .segment_info_format()
        .read(dir.clone(), "_123", &id, io_context)?;
      if info2.get_index_sort().is_some() {
        assert!(info2.get_index_sort().is_some());
        assert!(*sort_clone.as_ref().unwrap() == info2.get_index_sort().unwrap());
      } else {
        assert!(sort_clone.is_none())
      }
      dir.as_ref().close()?;
    }
    Ok(())
  }
  /// Test segment infos write that hits error immediately on open. make sure we get our
  /// error back, no file handle leaks, etc.
  fn test_exception_on_create_output(&self) -> Result<()> {
    let mut random = random();
    let enabled = Arc::new(AtomicBool::new(false));
    let dir = Arc::new(new_mock_directory(&mut random)?);
    dir.fail_on(Box::new(FailOnCreateOutput {
      enabled: enabled.clone(),
    }));
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let mut info = SegmentInfo::new(
      dir.clone(),
      Some(self.get_versions()[0].clone()),
      Some(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      HashMap::new(),
      id,
      HashMap::new(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;

    enabled.store(true, Ordering::SeqCst);
    match (codec.segment_info_format().write(
      dir.as_ref(),
      &mut info,
      IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
    ))
    .map_err(LuceneError::into_kind)
    {
      Err(LuceneErrorKind::Io { source, .. }) | Err(LuceneErrorKind::IoWithPath { source, .. }) => {
        assert!(
          source
            .get_ref()
            .is_some_and(|source| source.is::<FakeIOException>()),
          "expected FakeIOException, got {source}"
        );
      },
      Err(error) => return Err(error.into()),
      Ok(()) => panic!("expected FakeIOException"),
    }
    enabled.store(false, Ordering::SeqCst);

    dir.as_ref().close()?;
    Ok(())
  }
  /// Test segment infos write that hits error on close. make sure we get our error back, no
  /// file handle leaks, etc.
  fn test_exception_on_close_output(&self) -> Result<()> {
    let mut random = random();
    let enabled = Arc::new(AtomicBool::new(false));
    let dir = Arc::new(new_mock_directory(&mut random)?);
    dir.fail_on(Box::new(FailOnCloseOutput {
      enabled: enabled.clone(),
    }));
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let mut info = SegmentInfo::new(
      dir.clone(),
      Some(self.get_versions()[0].clone()),
      Some(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      HashMap::new(),
      id,
      HashMap::new(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;

    enabled.store(true, Ordering::SeqCst);
    match (codec.segment_info_format().write(
      dir.as_ref(),
      &mut info,
      IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
    ))
    .map_err(LuceneError::into_kind)
    {
      Err(LuceneErrorKind::Io { source, .. }) | Err(LuceneErrorKind::IoWithPath { source, .. }) => {
        assert!(
          source
            .get_ref()
            .is_some_and(|source| source.is::<FakeIOException>()),
          "expected FakeIOException, got {source}"
        );
      },
      Err(error) => return Err(error.into()),
      Ok(()) => panic!("expected FakeIOException"),
    }
    enabled.store(false, Ordering::SeqCst);

    dir.as_ref().close()?;
    Ok(())
  }
  /// Test segment infos read that hits error immediately on open. make sure we get our error
  /// back, no file handle leaks, etc.
  fn test_exception_on_open_input(&self) -> Result<()> {
    let mut random = random();
    let enabled = Arc::new(AtomicBool::new(false));
    let dir = Arc::new(new_mock_directory(&mut random)?);
    dir.fail_on(Box::new(FailOnOpenInput {
      enabled: enabled.clone(),
    }));
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let mut info = SegmentInfo::new(
      dir.clone(),
      Some(self.get_versions()[0].clone()),
      Some(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      HashMap::new(),
      id,
      HashMap::new(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;
    codec.segment_info_format().write(
      dir.as_ref(),
      &mut info,
      IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
    )?;

    enabled.store(true, Ordering::SeqCst);
    match (codec.segment_info_format().read(
      dir.clone(),
      "_123",
      &id,
      IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
    ))
    .map_err(LuceneError::into_kind)
    {
      Err(LuceneErrorKind::Io { source, .. }) | Err(LuceneErrorKind::IoWithPath { source, .. }) => {
        assert!(
          source
            .get_ref()
            .is_some_and(|source| source.is::<FakeIOException>()),
          "expected FakeIOException, got {source}"
        );
      },
      Err(error) => return Err(error.into()),
      Ok(_) => panic!("expected FakeIOException"),
    }
    enabled.store(false, Ordering::SeqCst);

    dir.as_ref().close()?;
    Ok(())
  }
  /// Test segment infos read that hits error on close make sure we get our error back, no
  /// file handle leaks, etc.
  fn test_exception_on_close_input(&self) -> Result<()> {
    let mut random = random();
    let enabled = Arc::new(AtomicBool::new(false));
    let dir = Arc::new(new_mock_directory(&mut random)?);
    dir.fail_on(Box::new(FailOnCloseInput {
      enabled: enabled.clone(),
    }));
    let codec = self.get_codec()?;
    let id = StringHelper::random_id();
    let mut info = SegmentInfo::new(
      dir.clone(),
      Some(self.get_versions()[0].clone()),
      Some(self.get_versions()[0].clone()),
      "_123",
      1,
      false,
      false,
      Some(codec.clone()),
      HashMap::new(),
      id,
      HashMap::new(),
      None,
    )?;
    info.set_files(HashSet::<String>::new())?;
    codec.segment_info_format().write(
      dir.as_ref(),
      &mut info,
      IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
    )?;

    enabled.store(true, Ordering::SeqCst);
    match (codec.segment_info_format().read(
      dir.clone(),
      "_123",
      &id,
      IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?,
    ))
    .map_err(LuceneError::into_kind)
    {
      Err(LuceneErrorKind::Io { source, .. }) | Err(LuceneErrorKind::IoWithPath { source, .. }) => {
        assert!(
          source
            .get_ref()
            .is_some_and(|source| source.is::<FakeIOException>()),
          "expected FakeIOException, got {source}"
        );
      },
      Err(error) => return Err(error.into()),
      Ok(_) => panic!("expected FakeIOException"),
    }
    enabled.store(false, Ordering::SeqCst);

    dir.as_ref().close()?;
    Ok(())
  }

  /// Sets some otherwise hard-to-test properties: random segment names, ID
  /// values, document count, etc. and round-trips
  fn test_random<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let versions = self.get_versions();
    let codec = self.get_codec()?;
    let io_context = IO_CONTEXT_DEFAULT.as_ref().map_err(Clone::clone)?;

    for _ in 0..10 {
      let dir = new_directory_shared(random)?;
      let version = versions[random.random_range(0..versions.len())].clone();
      let random_segment_index = random.random::<i64>().abs();
      let big_int = if random_segment_index != i64::MIN {
        BigInt::from(random_segment_index)
      } else {
        BigInt::from(random.random_range(0..i32::MAX) as i64)
      };
      let name = format!("_{}", big_int.to_str_radix(36));
      let doc_count = TestUtil::next_int(random, 1, MAX_DOCS);
      let is_compound_file = random.random_bool(0.5);
      let mut files = HashSet::new();
      let num_files = random.random_range(0..10);
      for j in 0..num_files {
        let file = IndexFileNames::segment_file_name(&name, "", &j.to_string());
        files.insert(file.clone());
        let mut output = dir.create_output(&file, io_context)?;
        output.close()?;
      }
      let mut diagnostics = HashMap::new();
      let num_diags = random.random_range(0..10);
      for _ in 0..num_diags {
        diagnostics.insert(
          TestUtil::random_unicode_string(random),
          TestUtil::random_unicode_string(random),
        );
      }
      let mut id = [0; StringHelper::ID_LENGTH];
      random.fill(&mut id[..]);
      let mut attributes = HashMap::new();
      let num_attributes = random.random_range(0..10);
      for _ in 0..num_attributes {
        attributes.insert(
          TestUtil::random_unicode_string(random),
          TestUtil::random_unicode_string(random),
        );
      }
      let mut info = SegmentInfo::new(
        dir.clone(),
        Some(version.clone()),
        None,
        name.as_str(),
        doc_count,
        is_compound_file,
        false,
        Some(codec.clone()),
        diagnostics,
        id,
        attributes,
        None,
      )?;
      info.set_files(&files)?;
      codec
        .segment_info_format()
        .write(dir.as_ref(), &mut info, io_context)?;
      let info2 = codec
        .segment_info_format()
        .read(dir.clone(), &name, &id, io_context)?;
      Self::assert_equals(&info, &info2)?;
      dir.as_ref().close()?;
    }
    Ok(())
  }
  fn assert_equals<D>(expected: &SegmentInfo<D>, actual: &SegmentInfo<D>) -> Result<()>
  where
    D: Directory,
  {
    assert!(
      Arc::ptr_eq(&expected.dir, &actual.dir),
      "Directory references are not the same"
    );
    assert_eq!(expected.name, actual.name, "Segment names do not match");
    assert_eq!(*expected.files()?, *actual.files()?, "Files do not match");
    // The segment list supplies the codec, so it is outside the segment-info format comparison.
    assert_eq!(
      *expected.get_diagnostics(),
      *actual.get_diagnostics(),
      "Diagnostics do not match"
    );
    assert_eq!(
      expected.max_doc()?,
      actual.max_doc()?,
      "MaxDoc values do not match"
    );
    assert_eq!(
      expected.get_id(),
      actual.get_id(),
      "Segment IDs do not match"
    );
    assert_eq!(
      expected.get_use_compound_file(),
      actual.get_use_compound_file(),
      "UseCompoundFile values do not match"
    );
    assert_eq!(
      expected.get_version_ref().unwrap(),
      actual.get_version_ref().unwrap(),
      "Versions do not match"
    );
    assert_eq!(
      *expected.get_attributes()?,
      *actual.get_attributes()?,
      "Attributes do not match"
    );
    Ok(())
  }

  /// Returns the versions to exercise with this segment info format.
  fn get_versions(&self) -> Vec<Version>;
  fn supports_index_sort(&self) -> bool {
    true
  }

  fn supports_has_blocks(&self) -> bool {
    true
  }
  /// Whether this format records the minimum version.
  fn supports_min_version(&self) -> bool {
    true
  }
}

impl<T> BaseIndexFileFormatTestCaseDefaults<T> for BaseSegmentInfoFormatTestCaseDefaults
where
  T: BaseSegmentInfoFormatTestCase,
{
  fn add_random_fields<R>(_test_case: &T, random: &mut R, document: &mut Document) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    document.add(StoredField::from_string(
      "foobar",
      TestUtil::random_simple_string(random),
    )?);
    Ok(())
  }
}
struct FailOnCreateOutput {
  enabled: Arc<AtomicBool>,
}

impl<D> Failure<D> for FailOnCreateOutput
where
  D: Directory,
{
  fn eval_with_context(
    &mut self,
    _dir: &MockDirectoryWrapper<D>,
    context: &FailureContext,
  ) -> Result<()> {
    if self.enabled.load(Ordering::SeqCst) && context.point() == FailurePoint::CreateOutput {
      return Err(LuceneError::io(Error::other(FakeIOException)));
    }
    Ok(())
  }

  fn set_do_fail(&mut self) {
    self.enabled.store(true, Ordering::SeqCst);
  }

  fn clear_do_fail(&mut self) {
    self.enabled.store(false, Ordering::SeqCst);
  }
}

struct FailOnCloseOutput {
  enabled: Arc<AtomicBool>,
}

impl<D> Failure<D> for FailOnCloseOutput
where
  D: Directory,
{
  fn eval_with_context(
    &mut self,
    _dir: &MockDirectoryWrapper<D>,
    context: &FailureContext,
  ) -> Result<()> {
    if self.enabled.load(Ordering::SeqCst) && context.point() == FailurePoint::CloseOutput {
      return Err(LuceneError::io(Error::other(FakeIOException)));
    }
    Ok(())
  }

  fn set_do_fail(&mut self) {
    self.enabled.store(true, Ordering::SeqCst);
  }

  fn clear_do_fail(&mut self) {
    self.enabled.store(false, Ordering::SeqCst);
  }
}

struct FailOnOpenInput {
  enabled: Arc<AtomicBool>,
}

impl<D> Failure<D> for FailOnOpenInput
where
  D: Directory,
{
  fn eval_with_context(
    &mut self,
    _dir: &MockDirectoryWrapper<D>,
    context: &FailureContext,
  ) -> Result<()> {
    if self.enabled.load(Ordering::SeqCst) && context.point() == FailurePoint::OpenInput {
      return Err(LuceneError::io(Error::other(FakeIOException)));
    }
    Ok(())
  }

  fn set_do_fail(&mut self) {
    self.enabled.store(true, Ordering::SeqCst);
  }

  fn clear_do_fail(&mut self) {
    self.enabled.store(false, Ordering::SeqCst);
  }
}

struct FailOnCloseInput {
  enabled: Arc<AtomicBool>,
}

impl<D> Failure<D> for FailOnCloseInput
where
  D: Directory,
{
  fn eval_with_context(
    &mut self,
    _dir: &MockDirectoryWrapper<D>,
    context: &FailureContext,
  ) -> Result<()> {
    if self.enabled.load(Ordering::SeqCst) && context.point() == FailurePoint::CloseInput {
      return Err(LuceneError::io(Error::other(FakeIOException)));
    }
    Ok(())
  }

  fn set_do_fail(&mut self) {
    self.enabled.store(true, Ordering::SeqCst);
  }

  fn clear_do_fail(&mut self) {
    self.enabled.store(false, Ordering::SeqCst);
  }
}
