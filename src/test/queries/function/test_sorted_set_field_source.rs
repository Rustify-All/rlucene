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
use crate::core::document::sorted_set_doc_values_field::SortedSetDocValuesField;
use crate::core::index::BytesRef;
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::no_merge_policy::NoMergePolicy;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::sort_field::SortFiledBase;
use crate::core::search::sorted_set_sort_field::SortedSetSortField;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::queries::function::function_values::FunctionValues;
use crate::queries::function::value_source::ValueSource;
use crate::queries::function::valuesource::sorted_set_field_source::SortedSetFieldSource;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, new_searcher, new_string_field, random,
};
use rand::RngExt;
use std::collections::HashMap;

#[allow(dead_code)] // for quick search
struct TestSortedSetFieldSource;

#[test]
fn test_simple() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut conf = new_index_writer_config(&mut random)?;
  conf.set_max_buffered_docs(2); // generate few segments
  conf.set_merge_policy(NoMergePolicy::default()); // prevent merges for this test
  let writer = IndexWriter::new(dir.clone(), conf)?;
  let mut field_types = HashMap::new();
  let mut doc = Document::new();
  doc.add(SortedSetDocValuesField::new(
    "value",
    BytesRef::<Vec<u8>>::from_string("baz"),
  ));
  doc.add(new_string_field(
    &mut random,
    "id",
    "2",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(doc)?;
  let mut doc = Document::new();
  doc.add(SortedSetDocValuesField::new(
    "value",
    BytesRef::<Vec<u8>>::from_string("foo"),
  ));
  doc.add(SortedSetDocValuesField::new(
    "value",
    BytesRef::<Vec<u8>>::from_string("bar"),
  ));
  doc.add(new_string_field(
    &mut random,
    "id",
    "1",
    Store::Yes,
    &mut field_types,
  )?);
  writer.add_document(doc)?;
  writer.close()?;

  let ir = directory_reader::open(dir.clone())?;
  let searcher = new_searcher(&mut random, ir)?;
  let [ar] = searcher.get_leaf_contexts()? else {
    panic!("expected a single leaf")
  };
  let vs = SortedSetFieldSource::new("value");
  let mut values = vs.get_values(&searcher, ar)?;
  assert_eq!(Some("baz"), values.str_val(0)?.as_deref());
  assert_eq!(Some("bar"), values.str_val(1)?.as_deref());

  // Test SortField optimization.
  let reverse = random.random();
  let vssf = vs.get_sort_field(reverse)?;
  let sf = SortedSetSortField::new("value", reverse)?;
  assert!(sf == vssf);
  let vssf = vssf.rewrite(&searcher)?.unwrap_or_else(|| vssf.into());
  let sf = sf.rewrite(&searcher)?.unwrap_or_else(|| sf.into());
  assert!(sf == vssf);

  // Test scorer.
  let vs = SortedSetFieldSource::new("value");
  let values = vs.get_values(&searcher, ar)?;
  let mut vss = values.get_range_scorer(ar, Some("a"), Some("z"), true, true)?;
  // The scorer owns the same values that Java reads through the original reference.
  let doc = vss.next_doc()?;
  assert_eq!(Some("baz"), vss.values_mut().str_val(doc)?.as_deref());
  let doc = vss.next_doc()?;
  assert_eq!(Some("bar"), vss.values_mut().str_val(doc)?.as_deref());
  searcher.get_index_reader().close()?;
  dir.close()?;
  Ok(())
}
