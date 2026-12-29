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
use crate::core::document::field::FieldBase;
use crate::core::document::fields::Fields;
use crate::core::document::numeric_doc_values_field::NumericDocValuesField;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::store::ByteBuffersDirectory;
use crate::core::store::directory::{DirEnum, Directory};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::packed::PackedInts;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::base_doc_values_format_test_case::BaseDocValuesFormatTestCase;
use crate::test_framework::core::util::test_util::TestUtil;
use rand::Rng;
use rand::RngExt;
use rand::prelude::IndexedRandom;

/// Adds compression checks to the shared doc values format tests.
pub trait BaseCompressingDocValuesFormatTestCase: BaseDocValuesFormatTestCase {
  fn dir_size<D>(&self, directory: &D) -> Result<usize>
  where
    D: Directory,
  {
    let mut size = 0;
    for file in directory.list_all()? {
      size += directory.file_length(&file)?;
    }
    Ok(size)
  }

  fn test_unique_values_compression<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let dir = DirEnum::for_test(ByteBuffersDirectory::new());
    let analyzer = MockAnalyzer::new(random);
    let iwc = IndexWriterConfig::with_analyzer(analyzer)?;
    let iwriter = IndexWriter::new(dir.clone(), iwc)?;

    let unique_value_count = TestUtil::next_usize(random, 1, 256);
    let mut values = Vec::with_capacity(unique_value_count);

    let mut doc = Document::new();
    doc.add(NumericDocValuesField::new("dv", 0));
    for _ in 0..300 {
      let value = if values.len() < unique_value_count {
        let value = random.random::<i64>();
        values.push(value);
        value
      } else {
        *values.choose(random).unwrap()
      };
      let Some(Fields::NumericDocValues(dvf)) = doc.get_field_mut("dv") else {
        unreachable!("dv should be a NumericDocValuesField");
      };
      dvf.set_long_value(value)?;
      iwriter.add_document(&mut doc)?;
    }
    iwriter.force_merge(1)?;
    let size1 = self.dir_size(dir.as_ref())?;
    for _ in 0..20 {
      let Some(Fields::NumericDocValues(dvf)) = doc.get_field_mut("dv") else {
        unreachable!("dv should be a NumericDocValuesField");
      };
      dvf.set_long_value(*values.choose(random).unwrap())?;
      iwriter.add_document(&mut doc)?;
    }
    iwriter.force_merge(1)?;
    let size2 = self.dir_size(dir.as_ref())?;
    // Additional values should cost less than eight bytes apiece.
    assert!(size2 < size1 + 8 * 20);

    iwriter.close()?;
    Ok(())
  }

  fn test_date_compression<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let dir = DirEnum::for_test(ByteBuffersDirectory::new());
    let analyzer = MockAnalyzer::new(random);
    let iwc = IndexWriterConfig::with_analyzer(analyzer)?;
    let iwriter = IndexWriter::new(dir.clone(), iwc)?;

    // Use a prime base.
    let base = 13_i64;
    let day = 1000_i64 * 60 * 60 * 24;

    let mut doc = Document::new();
    doc.add(NumericDocValuesField::new("dv", 0));
    for _ in 0..300 {
      let Some(Fields::NumericDocValues(dvf)) = doc.get_field_mut("dv") else {
        unreachable!("dv should be a NumericDocValuesField");
      };
      dvf.set_long_value(base + random.random_range(0..1000) * day)?;
      iwriter.add_document(&mut doc)?;
    }
    iwriter.force_merge(1)?;
    let size1 = self.dir_size(dir.as_ref())?;
    for _ in 0..50 {
      let Some(Fields::NumericDocValues(dvf)) = doc.get_field_mut("dv") else {
        unreachable!("dv should be a NumericDocValuesField");
      };
      dvf.set_long_value(base + random.random_range(0..1000) * day)?;
      iwriter.add_document(&mut doc)?;
    }
    iwriter.force_merge(1)?;
    let size2 = self.dir_size(dir.as_ref())?;
    // Check that the extra values take less space than simple bit packing would require.
    let packed_cost = (PackedInts::bits_required(day)? as usize * 50) / 8;
    assert!(size2 < size1 + packed_cost);

    iwriter.close()?;
    Ok(())
  }

  fn test_single_big_value_compression<R>(&self, random: &mut R) -> Result<()>
  where
    R: Rng + ?Sized,
  {
    let dir = DirEnum::for_test(ByteBuffersDirectory::new());
    let analyzer = MockAnalyzer::new(random);
    let iwc = IndexWriterConfig::with_analyzer(analyzer)?;
    let iwriter = IndexWriter::new(dir.clone(), iwc)?;

    let mut doc = Document::new();
    doc.add(NumericDocValuesField::new("dv", 0));
    for i in 0..20000 {
      let Some(Fields::NumericDocValues(dvf)) = doc.get_field_mut("dv") else {
        unreachable!("dv should be a NumericDocValuesField");
      };
      dvf.set_long_value((i & 1023) as i64)?;
      iwriter.add_document(&mut doc)?;
    }
    iwriter.force_merge(1)?;
    let size1 = self.dir_size(dir.as_ref())?;
    let Some(Fields::NumericDocValues(dvf)) = doc.get_field_mut("dv") else {
      unreachable!("dv should be a NumericDocValuesField");
    };
    dvf.set_long_value(i64::MAX)?;
    iwriter.add_document(doc)?;
    iwriter.force_merge(1)?;
    let size2 = self.dir_size(dir.as_ref())?;
    // One outlier should not increase the bits per value across the entire field.
    assert!(size2 < size1 + (20000 * (63 - 10)) / 8);

    iwriter.close()?;
    Ok(())
  }
}
