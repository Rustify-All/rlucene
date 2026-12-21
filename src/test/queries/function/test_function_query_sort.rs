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
use crate::core::index::index_reader::IndexReader;
use crate::core::search::sort_field::{SortField, SortFieldType, SortFiledBase};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::valuesource::double_field_source::DoubleFieldSource;
use crate::queries::function::valuesource::float_field_source::FloatFieldSource;
use crate::queries::function::valuesource::int_field_source::IntFieldSource;
use crate::queries::function::valuesource::long_field_source::LongFieldSource;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_searcher, random,
};
use rand::RngExt;

/// Tests that get_sort_field works for function queries.
#[allow(dead_code)] // for quick search
struct TestFunctionQuerySort;

#[test]
fn test_optimized_field_source_function_sorting() -> Result<()> {
  // Index contents don't matter for this test.
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let iwc = new_index_writer_config(&mut random)?;
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;

  let reverse = random.random();

  let vs = IntFieldSource::new("int_field");
  let sf = SortField::with_reverse(Some("int_field"), SortFieldType::Int, reverse)?;
  let vssf = vs.get_sort_field(reverse)?;
  assert!(sf == vssf);
  let sf = sf.rewrite(&searcher)?.unwrap_or_else(|| sf.into());
  let vssf = vssf.rewrite(&searcher)?.unwrap_or_else(|| vssf.into());
  assert!(sf == vssf);

  let vs = FloatFieldSource::new("float_field");
  let sf = SortField::with_reverse(Some("float_field"), SortFieldType::Float, reverse)?;
  let vssf = vs.get_sort_field(reverse)?;
  assert!(sf == vssf);
  let sf = sf.rewrite(&searcher)?.unwrap_or_else(|| sf.into());
  let vssf = vssf.rewrite(&searcher)?.unwrap_or_else(|| vssf.into());
  assert!(sf == vssf);

  let vs = DoubleFieldSource::new("double_field");
  let sf = SortField::with_reverse(Some("double_field"), SortFieldType::Double, reverse)?;
  let vssf = vs.get_sort_field(reverse)?;
  assert!(sf == vssf);
  let sf = sf.rewrite(&searcher)?.unwrap_or_else(|| sf.into());
  let vssf = vssf.rewrite(&searcher)?.unwrap_or_else(|| vssf.into());
  assert!(sf == vssf);

  let vs = LongFieldSource::new("long_field");
  let sf = SortField::with_reverse(Some("long_field"), SortFieldType::Long, reverse)?;
  let vssf = vs.get_sort_field(reverse)?;
  assert!(sf == vssf);
  let sf = sf.rewrite(&searcher)?.unwrap_or_else(|| sf.into());
  let vssf = vssf.rewrite(&searcher)?.unwrap_or_else(|| vssf.into());
  assert!(sf == vssf);

  searcher.get_index_reader().close()?;
  dir.close()
}

#[test]
#[ignore = "requires ValueSourceSortField and ValueSourceComparatorSource"]
fn test_search_after_when_sorting_by_function_values() {}
