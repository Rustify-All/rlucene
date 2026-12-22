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
use crate::core::document::stored_field::StoredField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::stored_fields::StoredFields;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType, SortFiledBase};
use crate::core::search::top_docs::TopDocsLike;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::valuesource::double_const_value_source::DoubleConstValueSource;
use crate::queries::function::valuesource::double_field_source::DoubleFieldSource;
use crate::queries::function::valuesource::float_field_source::FloatFieldSource;
use crate::queries::function::valuesource::int_field_source::IntFieldSource;
use crate::queries::function::valuesource::long_field_source::LongFieldSource;
use crate::queries::function::valuesource::sum_float_function::SumFloatFunction;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_log_merge_policy, new_searcher, random,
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
fn test_search_after_when_sorting_by_function_values() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?); // depends on docid order
  let writer = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);

  let mut doc = Document::new();
  doc.add(StoredField::from_i32("value", 0)?);
  doc.add(NumericDocValuesField::new("value", 0));

  // Save docs unsorted (decreasing value n, n-1, ...).
  const NUM_VALS: usize = 5;
  for val in (1..=NUM_VALS as i32).rev() {
    let [Fields::Stored(field), Fields::NumericDocValues(dv_field)] =
      (&mut doc).into_iter().into_slice()
    else {
      panic!("expected stored and numeric doc values fields")
    };
    field.set_int_value(val)?;
    dv_field.set_long_value(i64::from(val))?;
    writer.add_document(&mut random, &mut doc)?;
  }

  // Open index.
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  let searcher = new_searcher(&mut random, reader)?;
  let reader = searcher.get_index_reader();

  // Trivial function that bypasses the single-field ValueSource sort optimization.
  let src = SumFloatFunction::new([
    IntFieldSource::new("value").into(),
    DoubleConstValueSource::new(1.0).into(),
  ]);
  // Make it a sort criterion.
  let sf = src
    .get_sort_field(false)?
    .rewrite(&searcher)?
    .expect("expected rewritten sort field");
  let order_by = Sort::with_fields([sf])?;

  // Get hits sorted by our FunctionValues (ascending values).
  let q = MatchAllDocsQuery::new();
  let hits = searcher.search_with_sort(q.clone(), reader.max_doc()? as usize, order_by.clone())?;
  assert_eq!(NUM_VALS, hits.score_docs().len());
  // Verify that sorting works in general.
  for (i, hit) in hits.score_docs().iter().enumerate() {
    let doc = reader.stored_fields()?.document(hit.doc())?;
    let value_from_doc = doc.get("value")?.unwrap().parse::<usize>().unwrap();
    assert_eq!(i + 1, value_from_doc);
  }

  // Now get hits after hit #2 using IndexSearcher.searchAfter().
  let after_idx = 1;
  let after_hit = hits.score_docs()[after_idx].as_field().unwrap();
  let hits = searcher.search_after(
    Some(after_hit.clone()),
    q,
    reader.max_doc()? as usize,
    order_by,
  )?;

  // Expected number of hits is NUM_VALS - 2.
  assert_eq!(NUM_VALS - (after_idx + 1), hits.score_docs().len());

  // Verify that hits are actually "after".
  let after_value = *after_hit.fields[0].as_f64().unwrap() as i32;
  for hit in hits.score_docs() {
    let doc = reader.stored_fields()?.document(hit.doc())?;
    let val = doc.get("value")?.unwrap().parse::<i32>().unwrap();
    assert!(after_value <= val);
    assert_ne!(after_hit.base.doc, hit.doc());
  }
  reader.close()?;
  dir.close()
}
