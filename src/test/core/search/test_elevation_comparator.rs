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
use crate::core::document::field_type::FieldType;
use crate::core::document::sorted_doc_values_field::SortedDocValuesField;
use crate::core::index::BytesRef;
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::index::directory_reader;
use crate::core::index::doc_values::{DocValues, Sorted};
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::dummy::dummy_disi::DummyDISI;
use crate::core::search::field_comparator::FieldComparator;
use crate::core::search::field_comparator_source::{
  FieldComparatorSource, FieldComparatorSourceEnum,
};
use crate::core::search::leaf_field_comparator::LeafFieldComparator;
use crate::core::search::pruning::Pruning;
use crate::core::search::scorable::Scorable;
use crate::core::search::similarities_impl::classic_similarity;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::{SortField, SortFieldType};
use crate::core::search::term_query::TermQuery;
use crate::core::search::top_docs::TopDocsLike;
use crate::core::search::top_field_collector_manager::TopFieldCollectorManager;
use crate::core::store::directory::DirEnum;
use crate::core::util::close::CloseableRef;
use crate::core::util::core_helper::IdentityArc;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::util::DefaultIndexSearchCR;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer,
  new_log_merge_policy_with_merge_factor, new_searcher, new_text_field, random,
};
use std::collections::HashMap;
use std::fmt::{self, Display};
use std::sync::Arc;

struct TestElevationComparator {
  directory: Arc<DirEnum>,
  searcher: DefaultIndexSearchCR,
  priority: HashMap<BytesRef<Vec<u8>>, i32>,
}
impl TestElevationComparator {
  fn set_up() -> Result<Self> {
    let mut random = random();
    let directory = new_directory_shared(&mut random)?;
    let analyzer = MockAnalyzer::new(&mut random);
    let mut config = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
    config.set_max_buffered_docs(2);
    config.set_merge_policy(new_log_merge_policy_with_merge_factor(&mut random, 1000)?);
    let writer = IndexWriter::new(directory.clone(), config)?;
    let similarity = classic_similarity::new();
    let mut field_types = HashMap::new();
    for (id, title) in [
      ("a", "ipod"),
      ("b", "ipod ipod"),
      ("c", "ipod ipod ipod"),
      ("x", "boosted"),
      ("y", "boosted boosted"),
      ("z", "boosted boosted boosted"),
    ] {
      let doc = adoc(&["id", id, "title", title, "str_s", id], &mut field_types)?;
      writer.add_document_with_similarity(doc, &similarity)?;
    }
    let reader = directory_reader::open_from_writer(&writer)?;
    writer.close()?;
    let searcher = new_searcher(&mut random, reader)?;
    Ok(Self {
      directory,
      searcher,
      priority: HashMap::new(),
    })
  }
  fn tear_down(self) -> Result<()> {
    self.searcher.get_index_reader().close()?;
    self.directory.close()
  }
}

#[test]
fn test_sorting() -> Result<()> {
  let mut test = TestElevationComparator::set_up()?;
  test.run_test(false)?;
  test.tear_down()
}

#[test]
fn test_sorting_reversed() -> Result<()> {
  let mut test = TestElevationComparator::set_up()?;
  test.run_test(true)?;
  test.tear_down()
}
impl TestElevationComparator {
  fn run_test(&mut self, reversed: bool) -> Result<()> {
    let mut newq = Builder::new();
    let query = TermQuery::new(Term::from_text("title", "ipod"));
    newq.add(query, Occur::Should)?;
    newq.add(
      self.get_elevated_query(&["id", "a", "id", "x"])?,
      Occur::Should,
    )?;
    let source = ElevationComparatorSource {
      priority: self.priority.clone(),
    };
    let sort = Sort::with_fields([
      SortField::with_comparator(
        Some("id"),
        Some(FieldComparatorSourceEnum::Elevation(IdentityArc::new(
          Arc::new(source),
        ))),
      )?,
      SortField::with_reverse::<String>(None, SortFieldType::Score, reversed)?,
    ])?;
    let top_docs = self.searcher.search_with_collector_manager(
      newq.build(),
      &TopFieldCollectorManager::new(sort, 50, i32::MAX as usize)?,
    )?;
    let hits = top_docs.score_docs();
    assert_eq!(4, hits.len());
    // Documents 0 and 3 were elevated.
    assert_eq!(0, hits[0].doc());
    assert_eq!(3, hits[1].doc());
    if reversed {
      assert_eq!(1, hits[2].doc());
      assert_eq!(2, hits[3].doc());
    } else {
      assert_eq!(2, hits[2].doc());
      assert_eq!(1, hits[3].doc());
    }
    Ok(())
  }
  fn get_elevated_query(&mut self, vals: &[&str]) -> Result<BoostQuery> {
    let mut b = Builder::new();
    let mut max = (vals.len() / 2) as i32 + 5;
    for &[field, value] in vals.as_chunks::<2>().0 {
      b.add(TermQuery::new(Term::from_text(field, value)), Occur::Should)?;
      self.priority.insert(BytesRef::from_string(value), max);
      max -= 1;
    }
    BoostQuery::new(b.build(), 0.0)
  }
}
fn adoc(vals: &[&str], field_types: &mut HashMap<String, FieldType>) -> Result<Document> {
  let mut doc = Document::new();
  for i in (0..vals.len() - 2).step_by(2) {
    doc.add(new_text_field(
      &mut random(),
      vals[i],
      vals[i + 1],
      Store::Yes,
      field_types,
    )?);
    if vals[i] == "id" {
      doc.add(SortedDocValuesField::new(
        vals[i].to_owned(),
        BytesRef::from_string(vals[i + 1]),
      ));
    }
  }
  Ok(doc)
}
#[derive(Clone)]
pub struct ElevationComparatorSource {
  priority: HashMap<BytesRef<Vec<u8>>, i32>,
}
impl Display for ElevationComparatorSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("ElevationComparatorSource")
  }
}
impl FieldComparatorSource for ElevationComparatorSource {
  type Comparator = ElevationComparator;
  fn new_comparator(
    &self,
    field_name: &str,
    num_hits: usize,
    _pruning: Pruning,
    _reversed: bool,
  ) -> Result<ElevationComparator> {
    Ok(ElevationComparator {
      priority: self.priority.clone(),
      field_name: field_name.to_string(),
      values: vec![0; num_hits],
      bottom_val: 0,
    })
  }
}
pub struct ElevationComparator {
  priority: HashMap<BytesRef<Vec<u8>>, i32>,
  field_name: String,
  values: Vec<i32>,
  bottom_val: i32,
}
pub struct ElevationLeafComparator<D> {
  id_index: D,
}
impl<D: SortedDocValues> ElevationLeafComparator<D> {
  fn doc_val(&mut self, doc: i32, cmp: &ElevationComparator) -> Result<i32> {
    if self.id_index.advance_exact(doc)? {
      let ord = self.id_index.ord_value()?;
      let term = self.id_index.lookup_ord(ord)?.into_owned();
      return Ok(cmp.priority.get(&term).copied().unwrap_or(0));
    }
    Ok(0)
  }
}
impl<D: SortedDocValues> LeafFieldComparator for ElevationLeafComparator<D> {
  type FieldComparator = ElevationComparator;
  fn set_bottom(&mut self, slot: usize, cmp: &mut ElevationComparator) -> Result<()> {
    cmp.bottom_val = cmp.values[slot];
    Ok(())
  }
  fn compare_top<S: Scorable + ?Sized>(
    &mut self,
    _doc: i32,
    _scorer: &mut S,
    _cmp: &mut ElevationComparator,
  ) -> Result<i32> {
    Err(LuceneError::unsupported_operation("compareTop"))
  }
  fn compare_bottom<S: Scorable + ?Sized>(
    &mut self,
    doc: i32,
    _scorer: &mut S,
    cmp: &mut ElevationComparator,
  ) -> Result<i32> {
    Ok(self.doc_val(doc, cmp)? - cmp.bottom_val)
  }
  fn copy<S: Scorable + ?Sized>(
    &mut self,
    slot: usize,
    doc: i32,
    _scorer: &mut S,
    cmp: &mut ElevationComparator,
  ) -> Result<()> {
    cmp.values[slot] = self.doc_val(doc, cmp)?;
    Ok(())
  }
  fn set_scorer<S: Scorable + ?Sized>(
    &mut self,
    _scorer: &mut S,
    _cmp: &mut ElevationComparator,
  ) -> Result<()> {
    Ok(())
  }
  type DocIdSetIteratorRef<'a>
    = DummyDISI
  where
    Self: 'a;
}
impl FieldComparator for ElevationComparator {
  type V = i32;
  type LeafFieldComparator<LR: LeafReader> = ElevationLeafComparator<Sorted<LR>>;
  fn get_leaf_comparator<LR: LeafReader>(
    &mut self,
    context: &LeafReaderContext<LR>,
  ) -> Result<Self::LeafFieldComparator<LR>> {
    Ok(ElevationLeafComparator {
      id_index: DocValues::get_sorted(context.reader(), &self.field_name)?,
    })
  }
  fn compare(&self, slot1: usize, slot2: usize) -> i32 {
    // The test priorities are small enough to subtract without overflow.
    self.values[slot2] - self.values[slot1]
  }
  fn compare_values(&self, first: Option<&i32>, second: Option<&i32>) -> Result<i32> {
    // Missing priorities count as zero and the small differences fit in i32.
    Ok(second.copied().unwrap_or(0) - first.copied().unwrap_or(0))
  }
  fn set_top_value(&mut self, _value: i32) -> Result<()> {
    Err(LuceneError::unsupported_operation("setTopValue"))
  }
  fn value(&self, slot: usize) -> Option<i32> {
    Some(self.values[slot])
  }
}
