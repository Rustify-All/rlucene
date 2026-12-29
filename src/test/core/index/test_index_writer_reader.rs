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
use crate::core::document::field::{Field, FieldBase, Store};
use crate::core::document::long_point::LongPoint;
use crate::core::document::string_field::StringField;
use crate::core::index::concurrent_merge_scheduler::ConcurrentMergeScheduler;
use crate::core::index::directory_reader::{self, DirectoryReader};
use crate::core::index::index_commit::IndexCommit;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::{IndexReaderWarmer, IndexReaderWarmerEnum, IndexWriter};
use crate::core::index::index_writer_config::{
  DEFAULT_RAM_BUFFER_SIZE_MB, DISABLE_AUTO_FLUSH, IndexWriterConfig,
};
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::live_index_writer_config::LeafSorter;
use crate::core::index::live_index_writer_config::LiveIndexWriterConfig;
use crate::core::index::merge_policy::MergePolicyEnum;
use crate::core::index::no_merge_policy::NoMergePolicy;
use crate::core::index::point_values::PointValues;
use crate::core::index::segment_reader::DefaultLeafReader;
use crate::core::index::simple_merged_segment_warmer::SimpleMergedSegmentWarmer;
use crate::core::index::standard_directory_reader::StandardDirectoryReader;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::search::index_searcher::{self, IndexSearcher};
use crate::core::search::term_query::TermQuery;
use crate::core::store::byte_buffers_directory::ByteBuffersDirectory;
use crate::core::store::directory::{DirEnum, Directory};
use crate::core::store::single_instance_lock_factory::SingleInstanceLockFactory;
use crate::core::util::Comparator;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::info_stream::{InfoStream, InfoStreamEnum};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::asserting_directory_reader::AssertingDirectoryReader;
use crate::test_framework::core::index::doc_helper::{DocHelper, STRING_TYPE_STORED_WITH_TVS};
use crate::test_framework::core::index::test_index_writer_reader::{count, create_index_no_close};
use crate::test_framework::core::store::mock_directory_wrapper::{
  Failure, FakeIOException, MockDirectoryWrapper,
};
use crate::test_framework::core::util::failure_context::{ExecutionMethod, FailureContext};
use crate::test_framework::core::util::lucene_test_case::{
  at_least, is_night_mode, new_directory_shared, new_index_writer_config,
  new_index_writer_config_with_analyzer, new_log_merge_policy,
  new_log_merge_policy_with_merge_factor, new_mock_directory_shared, new_text_field, random,
  random_from_seed,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::Error;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::thread;

#[allow(dead_code)] // for quick search
struct TestIndexWriterReader;

#[test]
fn test_add_close_open() -> Result<()> {
  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let iwc = new_index_writer_config(&mut random)?;

  let mut writer = IndexWriter::new(dir1.clone(), iwc)?;
  for i in 0..97 {
    // A concurrent merge can make the new reader stale immediately.
    let reader = directory_reader::open_from_writer(&writer)?;
    if i == 0 {
      writer.add_document(DocHelper::create_document(
        i,
        "x",
        1 + random.random_range(0..5),
      ))?;
    } else {
      let previous = random.random_range(0..i);
      match random.random_range(0..5) {
        0..=2 => {
          writer.add_document(DocHelper::create_document(
            i,
            "x",
            1 + random.random_range(0..5),
          ))?;
        },
        3 => {
          writer.update_document_with_term(
            Term::from_text("id", previous.to_string()),
            DocHelper::create_document(previous, "x", 1 + random.random_range(0..5)),
          )?;
        },
        4 => {
          writer.delete_documents_with_terms(vec![Term::from_text("id", previous.to_string())])?;
        },
        _ => unreachable!(),
      }
    }
    assert!(!reader.is_current()?);
    reader.close()?;
  }
  // Finish merging before testing the effect of a commit alone.
  writer.force_merge(1)?;
  let mut reader = directory_reader::open_from_writer(&writer)?;
  // Even with no additional documents to expose, the commit makes the NRT reader stale.
  writer.commit()?;

  assert!(!reader.is_current()?);
  reader.close()?;
  reader = directory_reader::open_from_writer(&writer)?;
  assert!(reader.is_current()?);
  writer.close()?;

  assert!(reader.is_current()?);
  let iwc = new_index_writer_config(&mut random)?;
  drop(writer);
  writer = IndexWriter::new(dir1.clone(), iwc)?;
  assert!(reader.is_current()?);
  writer.add_document(DocHelper::create_document(
    1,
    "x",
    1 + random.random_range(0..5),
  ))?;
  // Another writer's buffered changes are invisible to the original reader.
  assert!(reader.is_current()?);
  writer.close()?;
  // Closing the new writer publishes its changes.
  assert!(!reader.is_current()?);
  reader.close()?;
  Ok(())
}

#[test]
fn test_update_document() -> Result<()> {
  let do_full_merge = true;

  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  if iwc.get_max_buffered_docs() < 20 {
    iwc.set_max_buffered_docs(20);
  }
  // Disable merges so only the explicit changes can invalidate the readers.
  iwc.set_merge_policy(NoMergePolicy::default());
  let mut writer = IndexWriter::new(dir1.clone(), iwc)?;

  // Build the initial index without closing its writer.
  create_index_no_close(!do_full_merge, "index1", &writer)?;

  let r1 = directory_reader::open_from_writer(&writer)?;
  assert!(r1.is_current()?);

  let mut stored_fields = r1.stored_fields()?;
  let id10 = stored_fields
    .document(10)?
    .get_field("id")
    .expect("id field should exist")
    .string_value()?
    .expect("id field should be stored")
    .into_owned();

  let mut new_doc = stored_fields.document(10)?;
  new_doc.remove_field("id");
  new_doc.add(Field::new(
    "id",
    8000.to_string(),
    STRING_TYPE_STORED_WITH_TVS.clone(),
  ));
  writer.update_document_with_term(Term::from_text("id", &id10), new_doc)?;
  assert!(!r1.is_current()?);

  let r2 = directory_reader::open_from_writer(&writer)?;
  assert!(r2.is_current()?);
  assert_eq!(0, count(&mut random, &Term::from_text("id", &id10), &r2)?);
  assert_eq!(
    1,
    count(&mut random, &Term::from_text("id", 8000.to_string()), &r2)?
  );

  r1.close()?;
  assert!(r2.is_current()?);
  writer.close()?;
  // Closing the writer published a new commit.
  assert!(!r2.is_current()?);

  let r3 = directory_reader::open(dir1.clone())?;
  assert!(r3.is_current()?);
  assert!(!r2.is_current()?);
  assert_eq!(0, count(&mut random, &Term::from_text("id", id10), &r3)?);
  assert_eq!(
    1,
    count(&mut random, &Term::from_text("id", 8000.to_string()), &r3)?
  );
  drop(writer);
  writer = IndexWriter::new(dir1.clone(), new_index_writer_config(&mut random)?)?;
  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    "field",
    "a b c",
    Store::No,
    &mut Default::default(),
  )?);
  writer.add_document(doc)?;
  assert!(!r2.is_current()?);
  assert!(r3.is_current()?);

  writer.close()?;

  assert!(!r2.is_current()?);
  assert!(!r3.is_current()?);

  r2.close()?;
  r3.close()?;
  Ok(())
}

#[test]
fn test_is_current() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let iwc = new_index_writer_config(&mut random)?;
  let mut field_to_type = HashMap::new();
  let mut writer = IndexWriter::new(dir.clone(), iwc)?;
  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    "field",
    "a b c",
    Store::No,
    &mut field_to_type,
  )?);
  writer.add_document(doc)?;
  writer.close()?;
  drop(writer);
  let iwc = new_index_writer_config(&mut random)?;
  writer = IndexWriter::new(dir.clone(), iwc)?;
  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    "field",
    "a b c",
    Store::No,
    &mut field_to_type,
  )?);
  let nrt_reader = directory_reader::open_from_writer(&writer)?;
  assert!(nrt_reader.is_current()?);
  writer.add_document(doc)?;
  // An addition through this writer invalidates its NRT reader.
  assert!(!nrt_reader.is_current()?);
  // Finish merging before comparing reader views.
  writer.force_merge(1)?;
  assert!(!nrt_reader.is_current()?);
  nrt_reader.close()?;

  let dir_reader = directory_reader::open(dir.clone())?;
  let nrt_reader = directory_reader::open_from_writer(&writer)?;

  // Both views are current. Only the NRT reader can see the uncommitted addition.
  assert!(dir_reader.is_current()?);
  assert!(nrt_reader.is_current()?);
  assert_eq!(2, nrt_reader.max_doc()?);
  assert_eq!(1, dir_reader.max_doc()?);
  // Closing commits the changes and invalidates both readers opened before that commit.
  writer.close()?;
  assert!(!nrt_reader.is_current()?);
  assert!(!dir_reader.is_current()?);

  dir_reader.close()?;
  nrt_reader.close()?;
  Ok(())
}

/// Checks how adding indexes through the writer affects the reader.
#[test]
fn test_add_indexes() -> Result<()> {
  let do_full_merge = false;

  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  if iwc.get_max_buffered_docs() < 20 {
    iwc.set_max_buffered_docs(20);
  }
  // Disable merges so only the explicit changes can invalidate the readers.
  iwc.set_merge_policy(NoMergePolicy::default());
  let writer = IndexWriter::new(dir1.clone(), iwc)?;

  // Build the initial index without closing its writer.
  create_index_no_close(!do_full_merge, "index1", &writer)?;
  writer.flush()?;

  // Build a second index to import.
  let dir2 = new_directory_shared(&mut random)?;
  let writer2 = IndexWriter::new(dir2.clone(), new_index_writer_config(&mut random)?)?;
  create_index_no_close(!do_full_merge, "index2", &writer2)?;
  writer2.close()?;

  let r0 = directory_reader::open_from_writer(&writer)?;
  assert!(r0.is_current()?);
  drop(writer2);
  writer.add_indexes_from_directory(std::slice::from_ref(&dir2))?;
  assert!(!r0.is_current()?);
  r0.close()?;

  let r1 = directory_reader::open_from_writer(&writer)?;
  assert!(r1.is_current()?);

  writer.commit()?;

  // A commit counts as a change for an NRT reader.
  assert!(!r1.is_current()?);

  assert_eq!(200, r1.max_doc()?);

  let index2df = r1.doc_freq(&Term::from_text("indexname", "index2"))?;

  assert_eq!(100, index2df);

  let mut stored_fields = r1.stored_fields()?;
  // Verify that the documents came from different indexes.
  let doc5 = stored_fields.document(5)?;
  assert_eq!("index1", doc5.get("indexname")?.unwrap().as_ref());
  let doc150 = stored_fields.document(150)?;
  assert_eq!("index2", doc150.get("indexname")?.unwrap().as_ref());
  r1.close()?;
  writer.close()?;
  Ok(())
}

#[test]
fn test_add_indexes2() -> Result<()> {
  let do_full_merge = false;

  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  let writer = IndexWriter::new(dir1.clone(), iwc)?;

  let dir2 = new_directory_shared(&mut random)?;
  let mut iwc2 = new_index_writer_config(&mut random)?;
  iwc2.set_max_full_flush_merge_wait_millis(0);
  // Build a second index to import.
  let writer2 = IndexWriter::new(dir2.clone(), iwc2)?;
  create_index_no_close(!do_full_merge, "index2", &writer2)?;
  writer2.close()?;
  drop(writer2);
  writer.add_indexes_from_directory(std::slice::from_ref(&dir2))?;
  writer.add_indexes_from_directory(std::slice::from_ref(&dir2))?;
  writer.add_indexes_from_directory(std::slice::from_ref(&dir2))?;
  writer.add_indexes_from_directory(std::slice::from_ref(&dir2))?;
  writer.add_indexes_from_directory(std::slice::from_ref(&dir2))?;

  let r1 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(500, r1.max_doc()?);

  r1.close()?;
  writer.close()?;
  Ok(())
}

/// Checks reader visibility of documents deleted through the writer.
#[test]
fn test_delete_from_index_writer() -> Result<()> {
  let do_full_merge = true;

  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  let mut writer = IndexWriter::new(dir1.clone(), iwc)?;

  // Build the initial index without closing its writer.
  create_index_no_close(!do_full_merge, "index1", &writer)?;
  writer.flush_with_apply_merge_deletes(false, true)?;

  let r1 = directory_reader::open_from_writer(&writer)?;

  let mut stored_fields = r1.stored_fields()?;
  let id10 = stored_fields
    .document(10)?
    .get_field("id")
    .expect("id field should exist")
    .string_value()?
    .expect("id field should be stored")
    .into_owned();

  // A fresh NRT reader must exclude documents deleted through the writer.
  writer.delete_documents_with_terms(vec![Term::from_text("id", &id10)])?;
  let r2 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(1, count(&mut random, &Term::from_text("id", &id10), &r1)?);
  assert_eq!(0, count(&mut random, &Term::from_text("id", &id10), &r2)?);

  let id50 = stored_fields
    .document(50)?
    .get_field("id")
    .expect("id field should exist")
    .string_value()?
    .expect("id field should be stored")
    .into_owned();
  assert_eq!(1, count(&mut random, &Term::from_text("id", &id50), &r1)?);

  writer.delete_documents_with_terms(vec![Term::from_text("id", &id50)])?;

  let r3 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(0, count(&mut random, &Term::from_text("id", &id10), &r3)?);
  assert_eq!(0, count(&mut random, &Term::from_text("id", id50), &r3)?);

  let id75 = stored_fields
    .document(75)?
    .get_field("id")
    .expect("id field should exist")
    .string_value()?
    .expect("id field should be stored")
    .into_owned();
  writer
    .delete_documents_with_queries(vec![TermQuery::new(Term::from_text("id", &id75)).into()])?;
  let r4 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(1, count(&mut random, &Term::from_text("id", &id75), &r3)?);
  assert_eq!(0, count(&mut random, &Term::from_text("id", id75), &r4)?);

  r1.close()?;
  r2.close()?;
  r3.close()?;
  r4.close()?;
  writer.close()?;

  // Reopen the writer to verify that the delete reached the directory.
  drop(writer);
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  writer = IndexWriter::new(dir1.clone(), iwc)?;
  let w2r1 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(0, count(&mut random, &Term::from_text("id", id10), &w2r1)?);
  w2r1.close()?;
  writer.close()?;
  Ok(())
}

#[test]
fn test_add_indexes_and_do_deletes_threads() -> Result<()> {
  let mut random = random();
  let num_iter = if is_night_mode() { 2 } else { 1 };
  let num_dirs = if is_night_mode() { 3 } else { 2 };

  let main_dir = new_directory_shared(&mut random)?;

  let analyzer = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, analyzer)?;
  iwc
    .set_merge_policy(new_log_merge_policy(&mut random)?)
    .set_max_full_flush_merge_wait_millis(0);
  let main_writer = IndexWriter::new(main_dir.clone(), iwc)?;
  TestUtil::reduce_open_files(main_writer.as_ref())?;

  let mut add_dir_threads = AddDirectoriesThreads::new(&mut random, num_iter, main_writer.clone())?;
  add_dir_threads.launch_threads(&mut random, num_dirs);
  add_dir_threads.join_threads()?;

  // assert_eq!(100 + num_dirs * (3 * num_iter / 4) * add_dir_threads.num_threads
  //     * AddDirectoriesThreads::NUM_INIT_DOCS, main_writer.get_doc_stats()?.num_docs);
  assert_eq!(
    add_dir_threads.count.load(AtomicOrdering::SeqCst),
    main_writer.get_doc_stats()?.num_docs as usize
  );

  add_dir_threads.close(true)?;

  assert!(
    add_dir_threads
      .failures
      .lock()
      .expect("failures lock poisoned")
      .is_empty()
  );

  TestUtil::check_index(&mut random, main_dir.clone())?;

  let reader = directory_reader::open(main_dir.clone())?;
  assert_eq!(
    add_dir_threads.count.load(AtomicOrdering::SeqCst) as i32,
    reader.num_docs()?
  );
  // assert_eq!(100 + num_dirs * (3 * num_iter / 4) * add_dir_threads.num_threads
  //     * AddDirectoriesThreads::NUM_INIT_DOCS, reader.num_docs()?);
  reader.close()?;

  add_dir_threads.close_dir()?;
  main_dir.close()
}

struct AddDirectoriesThreads {
  add_dir: Arc<DirEnum>,
  num_dirs: usize,
  threads: Vec<thread::JoinHandle<()>>,
  main_writer: Arc<IndexWriter<DirEnum>>,
  failures: Arc<Mutex<Vec<String>>>,
  readers: Vec<Arc<StandardDirectoryReader<DirEnum>>>,
  count: Arc<AtomicUsize>,
  num_add_indexes: Arc<AtomicUsize>,
}

impl AddDirectoriesThreads {
  const NUM_INIT_DOCS: usize = 100;

  fn new<R>(random: &mut R, num_dirs: usize, main_writer: Arc<IndexWriter<DirEnum>>) -> Result<Self>
  where
    R: rand::Rng + ?Sized,
  {
    let add_dir = new_directory_shared(random)?;
    let analyzer = MockAnalyzer::new(random);
    let mut config = new_index_writer_config_with_analyzer(random, analyzer)?;
    config
      .set_max_full_flush_merge_wait_millis(0)
      .set_max_buffered_docs(2);
    let writer = IndexWriter::new(add_dir.clone(), config)?;
    TestUtil::reduce_open_files(&writer)?;
    for i in 0..Self::NUM_INIT_DOCS {
      writer.add_document(DocHelper::create_document(i as i32, "addindex", 4))?;
    }
    writer.close()?;

    let mut readers = Vec::with_capacity(num_dirs);
    for _ in 0..num_dirs {
      readers.push(Arc::new(directory_reader::open(add_dir.clone())?));
    }

    Ok(Self {
      add_dir,
      num_dirs,
      threads: Vec::new(),
      main_writer,
      failures: Arc::new(Mutex::new(Vec::new())),
      readers,
      count: Arc::new(AtomicUsize::new(0)),
      num_add_indexes: Arc::new(AtomicUsize::new(0)),
    })
  }

  fn join_threads(&mut self) -> Result<()> {
    for thread in self.threads.drain(..) {
      if thread.join().is_err() {
        return Err(LuceneError::illegal_state(
          "addIndexes worker thread panicked",
        ));
      }
    }
    Ok(())
  }

  fn close(&self, do_wait: bool) -> Result<()> {
    if do_wait {
      self.main_writer.close()
    } else {
      self.main_writer.rollback()
    }
  }

  fn close_dir(&self) -> Result<()> {
    for reader in &self.readers {
      reader.close()?;
    }
    self.add_dir.close()
  }

  fn handle(failures: &Mutex<Vec<String>>, error: String) {
    println!("{error}");
    failures.lock().expect("failures lock poisoned").push(error);
  }

  fn launch_threads<R>(&mut self, random: &mut R, num_iter: usize)
  where
    R: rand::Rng + ?Sized,
  {
    let num_threads = if is_night_mode() { 5 } else { 2 };
    for _ in 0..num_threads {
      let seed = random.random::<u64>();
      let add_dir = self.add_dir.clone();
      let main_writer = self.main_writer.clone();
      let failures = self.failures.clone();
      let readers = self.readers.clone();
      let count = self.count.clone();
      let num_add_indexes = self.num_add_indexes.clone();
      let num_dirs = self.num_dirs;
      self.threads.push(thread::spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
          let mut random = random_from_seed(seed);
          let mut dirs = Vec::with_capacity(num_dirs);
          for _ in 0..num_dirs {
            dirs.push(TestUtil::ram_copy_of(&mut random, add_dir.as_ref())?);
          }
          // let mut j = 0;
          // loop {
          //   println!("{}: iter j={j}", thread::current().name().unwrap_or("worker"));
          // only do addIndexes
          for j in 0..num_iter {
            Self::do_body(
              j,
              &dirs,
              main_writer.as_ref(),
              &readers,
              num_add_indexes.as_ref(),
              count.as_ref(),
            )?;
          }
          // if num_iter > 0 && j == num_iter { break; }
          // Self::do_body(j, &dirs, ...)?;
          // Self::do_body(5, &dirs, ...)?;
          // }
          Ok(())
        }));
        match result {
          Ok(Ok(())) => {},
          Ok(Err(error)) => Self::handle(failures.as_ref(), format!("{error:?}")),
          Err(payload) => {
            let message = if let Some(message) = payload.downcast_ref::<String>() {
              message.clone()
            } else if let Some(message) = payload.downcast_ref::<&str>() {
              (*message).to_string()
            } else {
              "addIndexes worker panicked".to_string()
            };
            Self::handle(failures.as_ref(), message);
          },
        }
      }));
    }
  }

  fn do_body(
    j: usize,
    dirs: &[Arc<ByteBuffersDirectory<SingleInstanceLockFactory>>],
    main_writer: &IndexWriter<DirEnum>,
    readers: &[Arc<StandardDirectoryReader<DirEnum>>],
    num_add_indexes: &AtomicUsize,
    count: &AtomicUsize,
  ) -> Result<()> {
    match j % 4 {
      0 => {
        main_writer.add_indexes_from_directory(dirs)?;
        main_writer.force_merge(1)?;
      },
      1 => {
        main_writer.add_indexes_from_directory(dirs)?;
        num_add_indexes.fetch_add(1, AtomicOrdering::SeqCst);
      },
      2 => {
        TestUtil::add_indexes_slowly(main_writer, readers)?;
      },
      3 => {
        main_writer.commit()?;
      },
      _ => unreachable!(),
    }
    count.fetch_add(
      dirs.len() * AddDirectoriesThreads::NUM_INIT_DOCS,
      AtomicOrdering::SeqCst,
    );
    Ok(())
  }
}

#[test]
fn test_index_writer_reopen_segment_full_merge() -> Result<()> {
  do_test_index_writer_reopen_segment(true)
}

#[test]
fn test_index_writer_reopen_segment() -> Result<()> {
  do_test_index_writer_reopen_segment(false)
}

/// Creates a segment and checks that a reader opened from the writer can see it.
fn do_test_index_writer_reopen_segment(do_full_merge: bool) -> Result<()> {
  // TODO: getAssertNoDeletesDirectory is not implemented, so this currently lacks the wrapper
  // assertion that reopened segments expose no deletes.
  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  let mut writer = IndexWriter::new(dir1.clone(), iwc)?;
  let r1 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(0, r1.max_doc()?);
  create_index_no_close(false, "index1", &writer)?;
  writer.flush_with_apply_merge_deletes(!do_full_merge, true)?;

  let iwr1 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(100, iwr1.max_doc()?);

  let r2 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(r2.max_doc()?, 100);
  // Add another hundred documents.
  for x in 10000..10000 + 100 {
    let d = DocHelper::create_document(x, "index1", 5);
    writer.add_document(d)?;
  }
  writer.flush_with_apply_merge_deletes(false, true)?;

  // A new version confirms that the reader was reopened internally.
  let iwr2 = directory_reader::open_from_writer(&writer)?;
  assert_ne!(iwr2.get_version()?, r1.get_version()?);
  assert_eq!(200, iwr2.max_doc()?);

  // The flushed segment must also be visible to a new NRT reader.
  let r3 = directory_reader::open_from_writer(&writer)?;
  assert_ne!(r2.get_version()?, r3.get_version()?);
  assert_eq!(200, r3.max_doc()?);

  // Release the readers before closing the writer.
  r1.close()?;
  iwr1.close()?;
  r2.close()?;
  r3.close()?;
  iwr2.close()?;
  // Reopen after closing the writer to verify that the 200 document slots reached the directory.
  writer.close()?;

  drop(writer);
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  writer = IndexWriter::new(dir1.clone(), iwc)?;
  let w2r1 = directory_reader::open_from_writer(&writer)?;
  assert_eq!(200, w2r1.max_doc()?);
  w2r1.close()?;
  writer.close()?;
  dir1.close()
}

#[test]
fn test_merge_warmer() -> Result<()> {
  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let warm_count = Arc::new(AtomicUsize::new(0));
  let cms = ConcurrentMergeScheduler::new();
  let mock = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, mock)?;
  // Count calls to the merged-segment warmer.
  iwc
    .set_max_buffered_docs(2)
    .set_max_full_flush_merge_wait_millis(0)
    .set_merged_segment_warmer(Some(IndexReaderWarmerEnum::custom(CountingWarmer {
      warm_count: warm_count.clone(),
    })))
    .set_merge_scheduler(cms.clone())
    .set_merge_policy(new_log_merge_policy_with_merge_factor(&mut random, 10)?);
  let writer = IndexWriter::new(dir1, iwc)?;

  // create the index
  create_index_no_close(false, "test", &writer)?;

  // get a reader to put writer into near real-time mode
  let r1 = directory_reader::open_from_writer(&writer)?;

  match &mut *writer.get_config()?.get_merge_policy_mut() {
    MergePolicyEnum::LogDoc(merge_policy) => merge_policy.set_merge_factor(2)?,
    MergePolicyEnum::LogBytesSize(merge_policy) => merge_policy.set_merge_factor(2)?,
    _ => panic!("expected LogMergePolicy variant"),
  }

  let num = if is_night_mode() { 100 } else { 10 };
  for i in 0..num {
    writer.add_document(DocHelper::create_document(i, "test", 4))?;
  }
  cms.sync()?;

  assert!(warm_count.load(AtomicOrdering::SeqCst) > 0);
  let count = warm_count.load(AtomicOrdering::SeqCst);

  writer.add_document(DocHelper::create_document(17, "test", 4))?;
  writer.force_merge(1)?;
  assert!(warm_count.load(AtomicOrdering::SeqCst) > count);

  writer.close()?;
  r1.close()?;
  Ok(())
}

#[test]
fn test_after_commit() -> Result<()> {
  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let cms = ConcurrentMergeScheduler::new();
  let mock = MockAnalyzer::new(&mut random);
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, mock)?;
  iwc
    .set_merge_scheduler(cms.clone())
    .set_max_full_flush_merge_wait_millis(0);
  let writer = IndexWriter::new(dir1.clone(), iwc)?;
  writer.commit()?;

  // create the index
  create_index_no_close(false, "test", &writer)?;

  // get a reader to put writer into near real-time mode
  let mut r1 = directory_reader::open_from_writer(&writer)?;
  TestUtil::check_index(&mut random, dir1.clone())?;
  writer.commit()?;
  TestUtil::check_index(&mut random, dir1)?;
  assert_eq!(100, r1.num_docs()?);

  for i in 0..10 {
    writer.add_document(DocHelper::create_document(i, "test", 4))?;
  }
  cms.sync()?;

  if let Some(r2) = directory_reader::open_if_changed(&r1)? {
    r1.close()?;
    r1 = r2;
  }
  assert_eq!(110, r1.num_docs()?);
  writer.close()?;
  r1.close()?;
  Ok(())
}

// The reader must remain usable after the writer closes.
#[test]
fn test_after_close() -> Result<()> {
  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  let writer = IndexWriter::new(dir1.clone(), iwc)?;

  // Build the initial index without closing its writer.
  create_index_no_close(false, "test", &writer)?;

  let r = directory_reader::open_from_writer(&writer)?;
  writer.close()?;

  TestUtil::check_index(&mut random, dir1)?;

  // Check the document count through the still-open reader.
  assert_eq!(100, r.num_docs()?);
  let q = TermQuery::new(Term::from_text("indexname", "test"));
  let searcher = index_searcher::from_reader(r)?;
  assert_eq!(100, searcher.count(q)?);

  let err = directory_reader::open_if_changed(searcher.reader_context.reader());
  assert!(err.is_err());

  searcher.reader_context.reader().close()?;
  Ok(())
}
// Stress reader refresh while importing other indexes.
#[cfg(feature = "nightly")]
#[test]
#[ignore = "nightly"]
fn test_during_add_indexes() -> Result<()> {
  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc
    .set_max_full_flush_merge_wait_millis(0)
    .set_merge_policy(new_log_merge_policy_with_merge_factor(&mut random, 2)?);
  let writer = IndexWriter::new(dir1.clone(), iwc)?;

  // Build the initial index without closing its writer.
  create_index_no_close(false, "test", writer.as_ref())?;
  writer.commit()?;

  let mut dirs = Vec::with_capacity(10);
  for _ in 0..10 {
    let copy = TestUtil::ram_copy_of(&mut random, dir1.as_ref())?;
    dirs.push(Arc::new(MockDirectoryWrapper::new(&mut random, copy)));
  }

  let mut r = directory_reader::open_from_writer(&writer)?;

  let num_iterations = 10;
  let failures = Arc::new(Mutex::new(Vec::new()));
  let thread_done = Arc::new(std::sync::atomic::AtomicBool::new(false));

  // Use a single importing thread because the writer acquires a write lock on every input
  // directory.
  let handle = {
    let writer = writer.clone();
    let dirs = dirs.clone();
    let failures = failures.clone();
    let thread_done = thread_done.clone();
    thread::spawn(move || {
      let result = (|| -> Result<()> {
        let mut count = 0;
        loop {
          count += 1;
          writer.add_indexes_from_directory(&dirs)?;
          writer.maybe_merge()?;
          if count >= num_iterations {
            break;
          }
        }
        Ok(())
      })();
      if let Err(e) = result {
        failures
          .lock()
          .expect("failures lock poisoned")
          .push(format!("{e:?}"));
      }
      thread_done.store(true, AtomicOrdering::SeqCst);
    })
  };

  let mut last_count = 0;
  while !thread_done.load(AtomicOrdering::SeqCst) {
    let r2 = directory_reader::open_if_changed(&r)?;
    if let Some(r2) = r2 {
      r.close()?;
      r = r2;
      let term = Term::from_text("indexname", "test");
      let count = count(&mut random, &term, &r)?;
      assert!(count >= last_count);
      last_count = count;
    }
  }

  handle.join().expect("addIndexes thread panicked");
  // Check the final view after the indexing thread finishes.
  let r2 = directory_reader::open_if_changed(&r)?;
  if let Some(r2) = r2 {
    r.close()?;
    r = r2;
  }
  let term = Term::from_text("indexname", "test");
  let count = count(&mut random, &term, &r)?;
  assert!(count >= last_count);

  assert!(failures.lock().expect("failures lock poisoned").is_empty());
  r.close()?;
  writer.close()?;
  Ok(())
}

// Stress reader refresh during concurrent additions and deletions.
#[test]
fn test_during_add_delete() -> Result<()> {
  let mut random = random();
  let dir1 = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_log_merge_policy_with_merge_factor(&mut random, 2)?);
  if is_night_mode() {
    // Avoid unnecessary flushes that could make large nightly runs time out.
    iwc.set_ram_buffer_size_mb(DEFAULT_RAM_BUFFER_SIZE_MB);
    iwc.set_max_buffered_docs(DISABLE_AUTO_FLUSH);
  }
  let writer = IndexWriter::new(dir1.clone(), iwc)?;

  // Build the initial index without closing its writer.
  create_index_no_close(false, "test", writer.as_ref())?;
  writer.commit()?;

  let mut r = directory_reader::open_from_writer(&writer)?;

  let iters = if is_night_mode() { 1000 } else { 10 };
  let failures = Arc::new(Mutex::new(Vec::new()));

  let num_threads = if is_night_mode() { 5 } else { 2 };
  let remaining_threads = Arc::new(AtomicUsize::new(num_threads));
  let mut threads = Vec::new();
  for _ in 0..num_threads {
    let writer = writer.clone();
    let failures = failures.clone();
    let seed = random.random();
    let remaining_threads = remaining_threads.clone();
    threads.push(thread::spawn(move || {
      let result = (|| -> Result<()> {
        let mut random = random_from_seed(seed);
        let mut count = 0;
        loop {
          for doc_upto in 0..10 {
            writer.add_document(DocHelper::create_document(10 * count + doc_upto, "test", 4))?;
          }
          count += 1;
          let limit = count * 10;
          for _ in 0..5 {
            let x = random.random_range(0..limit);
            writer.delete_documents_with_terms(vec![Term::from_text("field3", format!("b{x}"))])?;
          }
          if count >= iters {
            break;
          }
        }
        Ok(())
      })();
      if let Err(e) = result {
        failures
          .lock()
          .expect("failures lock poisoned")
          .push(format!("{e:?}"));
      }
      remaining_threads.fetch_sub(1, AtomicOrdering::SeqCst);
    }));
  }

  let mut sum = 0;
  while remaining_threads.load(AtomicOrdering::SeqCst) > 0 {
    let r2 = directory_reader::open_if_changed(&r)?;
    if let Some(r2) = r2 {
      r.close()?;
      r = r2;
      let term = Term::from_text("indexname", "test");
      sum += count(&mut random, &term, &r)?;
    }
  }

  for handle in threads {
    handle.join().expect("add/delete thread panicked");
  }
  // Run at least one search even if the worker finished immediately.
  let r2 = directory_reader::open_if_changed(&r)?;
  if let Some(r2) = r2 {
    r.close()?;
    r = r2;
  }
  let term = Term::from_text("indexname", "test");
  sum += count(&mut random, &term, &r)?;
  assert!(sum > 0);

  assert!(failures.lock().expect("failures lock poisoned").is_empty());
  writer.close()?;

  r.close()?;
  Ok(())
}

#[test]
fn test_force_merge_deletes() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(new_log_merge_policy(&mut random)?);
  let w = IndexWriter::new(dir.clone(), iwc)?;
  let mut field_to_type = HashMap::new();

  let mut doc = Document::new();
  doc.add(new_text_field(
    &mut random,
    "field",
    "a b c",
    Store::No,
    &mut field_to_type,
  )?);
  doc.add(StringField::from_string("id", "", Store::No)?);
  let mut doc0 = Document::new();
  doc0.add(new_text_field(
    &mut random,
    "field",
    "a b c",
    Store::No,
    &mut field_to_type,
  )?);
  doc0.add(StringField::from_string("id", "0", Store::No)?);
  w.add_document(doc0)?;
  let mut doc1 = Document::new();
  doc1.add(new_text_field(
    &mut random,
    "field",
    "a b c",
    Store::No,
    &mut field_to_type,
  )?);
  doc1.add(StringField::from_string("id", "1", Store::No)?);
  w.add_document(doc1)?;
  w.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;

  let r = directory_reader::open_from_writer(&w)?;
  w.force_merge_deletes()?;
  w.close()?;
  r.close()?;
  drop(w);
  let r = directory_reader::open(dir.clone())?;
  assert_eq!(1, r.num_docs()?);
  assert!(!r.has_deletions()?);
  r.close()?;
  Ok(())
}

#[test]
fn test_deletes_num_docs() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let w = IndexWriter::new(dir.clone(), new_index_writer_config(&mut random)?)?;
  let mut field_to_type = HashMap::new();

  let mut doc0 = Document::new();
  doc0.add(new_text_field(
    &mut random,
    "field",
    "a b c",
    Store::No,
    &mut field_to_type,
  )?);
  doc0.add(StringField::from_string("id", "0", Store::No)?);
  w.add_document(doc0)?;
  let mut doc1 = Document::new();
  doc1.add(new_text_field(
    &mut random,
    "field",
    "a b c",
    Store::No,
    &mut field_to_type,
  )?);
  doc1.add(StringField::from_string("id", "1", Store::No)?);
  w.add_document(doc1)?;
  let mut r = directory_reader::open_from_writer(&w)?;
  assert_eq!(2, r.num_docs()?);
  r.close()?;

  w.delete_documents_with_terms(vec![Term::from_text("id", "0")])?;
  r = directory_reader::open_from_writer(&w)?;
  assert_eq!(1, r.num_docs()?);
  r.close()?;

  w.delete_documents_with_terms(vec![Term::from_text("id", "1")])?;
  r = directory_reader::open_from_writer(&w)?;
  assert_eq!(0, r.num_docs()?);
  r.close()?;

  w.close()?;
  Ok(())
}

#[test]
fn test_empty_index() -> Result<()> {
  let mut random = random();
  // A writer must provide a reader before its empty index has been committed.
  let dir = new_directory_shared(&mut random)?;
  let w = IndexWriter::new(dir.clone(), new_index_writer_config(&mut random)?)?;
  let r = directory_reader::open_from_writer(&w)?;
  assert_eq!(0, r.num_docs()?);
  r.close()?;
  w.close()?;
  Ok(())
}

#[test]
fn test_segment_warmer() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let did_warm = Arc::new(AtomicBool::new(false));
  let cms = ConcurrentMergeScheduler::new();
  let mock = MockAnalyzer::new(&mut random);
  let mut merge_policy = new_log_merge_policy_with_merge_factor(&mut random, 10)?;
  match &mut merge_policy {
    MergePolicyEnum::LogDoc(merge_policy) => merge_policy.set_target_search_concurrency(1)?,
    MergePolicyEnum::LogBytesSize(merge_policy) => merge_policy.set_target_search_concurrency(1)?,
    _ => panic!("expected LogMergePolicy variant"),
  }
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, mock)?;
  iwc
    .set_max_buffered_docs(2)
    .set_reader_pooling(true)
    .set_merged_segment_warmer(Some(IndexReaderWarmerEnum::custom(AssertingTermWarmer {
      did_warm: did_warm.clone(),
    })))
    .set_merge_scheduler(cms.clone())
    .set_merge_policy(merge_policy);
  let w = IndexWriter::new(dir, iwc)?;

  let mut doc = Document::new();
  doc.add(StringField::from_string("foo", "bar", Store::No)?);
  for _ in 0..20 {
    w.add_document(&mut doc)?;
  }
  cms.sync()?;
  w.close()?;
  assert!(did_warm.load(AtomicOrdering::SeqCst));
  Ok(())
}

#[test]
fn test_simple_merged_segment_warmer() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let did_warm = Arc::new(AtomicBool::new(false));
  let info_stream = Arc::new(InfoStreamEnum::Custom(Box::new(SmswInfoStream {
    did_warm: did_warm.clone(),
  })));
  let cms = ConcurrentMergeScheduler::new();
  let mock = MockAnalyzer::new(&mut random);
  let mut merge_policy = new_log_merge_policy_with_merge_factor(&mut random, 10)?;
  match &mut merge_policy {
    MergePolicyEnum::LogDoc(merge_policy) => merge_policy.set_target_search_concurrency(1)?,
    MergePolicyEnum::LogBytesSize(merge_policy) => merge_policy.set_target_search_concurrency(1)?,
    _ => panic!("expected LogMergePolicy variant"),
  }
  let mut iwc = new_index_writer_config_with_analyzer(&mut random, mock)?;
  iwc
    .set_max_buffered_docs(2)
    .set_reader_pooling(true)
    .set_info_stream(info_stream.clone())
    .set_merged_segment_warmer(Some(SimpleMergedSegmentWarmer::new(info_stream).into()))
    .set_merge_scheduler(cms.clone())
    .set_merge_policy(merge_policy);
  let w = IndexWriter::new(dir, iwc)?;

  let mut doc = Document::new();
  doc.add(StringField::from_string("foo", "bar", Store::No)?);
  for _ in 0..20 {
    w.add_document(&mut doc)?;
  }
  cms.sync()?;
  w.close()?;
  assert!(did_warm.load(AtomicOrdering::SeqCst));
  Ok(())
}

#[test]
fn test_reopen_after_no_real_change() -> Result<()> {
  let mut random = random();
  let d = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  let w = IndexWriter::new(d.clone(), iwc)?;

  // Opening the first NRT reader starts reader pooling.
  let r = directory_reader::open_from_writer(&w)?;

  let r2 = directory_reader::open_if_changed(&r)?;
  assert!(r2.is_none());

  w.add_document(Document::new())?;
  let r3 = directory_reader::open_if_changed(&r)?;
  assert!(r3.is_some());
  let r3 = r3.unwrap();
  assert!(r3.get_version()? != r.get_version()?);
  assert!(r3.is_current()?);

  // The delete term matches no documents.
  w.delete_documents_with_terms(vec![Term::from_text("foo", "bar")])?;

  // The pending delete still marks the reader stale, even if reopening finds no actual change.
  assert!(!r3.is_current()?);
  let r4 = directory_reader::open_if_changed(&r3)?;
  assert!(r4.is_none());

  // The delete term matches no documents.
  w.delete_documents_with_terms(vec![Term::from_text("foo", "bar")])?;
  let r5 = directory_reader::open_if_changed_with_writer(&r3, &w)?;
  assert!(r5.is_none());

  r.close()?;
  r3.close()?;

  w.close()?;
  Ok(())
}

#[test]
fn test_nrt_open_exceptions() -> Result<()> {
  // LUCENE-5262: test that several failed attempts to obtain an NRT reader
  // don't leak file handles.
  let mut random = random();
  let dir = new_mock_directory_shared(&mut random)?;
  let should_fail = Arc::new(AtomicBool::new(false));
  dir.as_mock().fail_on(Box::new(FailOnGetReadOnlyClone {
    do_fail: false,
    should_fail: should_fail.clone(),
  }));

  let mock = MockAnalyzer::new(&mut random);
  let mut conf = new_index_writer_config_with_analyzer(&mut random, mock)?;
  conf.set_max_full_flush_merge_wait_millis(0);
  conf.set_merge_policy(NoMergePolicy::default()); // prevent merges from getting in the way
  let writer = IndexWriter::new(dir.clone(), conf)?;

  // create a segment and open an NRT reader
  writer.add_document(Document::new())?;
  directory_reader::open_from_writer(&writer)?.close()?;

  // add a new document so a new NRT reader is required
  writer.add_document(Document::new())?;

  // Fail two consecutive near-real-time opens. The first failure cleans up other readers. Cleanup
  // on the second attempt must neither leak file handles nor mask the injected error by closing a
  // reader twice.
  for _ in 0..2 {
    should_fail.store(true, AtomicOrdering::SeqCst);
    match (directory_reader::open_from_writer(&writer)).map_err(LuceneError::into_kind) {
      Err(LuceneErrorKind::Io { source, .. }) | Err(LuceneErrorKind::IoWithPath { source, .. }) => {
        assert!(
          source
            .get_ref()
            .is_some_and(|source| source.is::<FakeIOException>()),
          "expected FakeIOException, got {source}"
        );
      },
      Err(error) => return Err(error.into()),
      Ok(reader) => {
        reader.close()?;
        panic!("expected FakeIOException");
      },
    }
  }

  writer.close()?;
  dir.as_ref().close()?;
  Ok(())
}

struct FailOnGetReadOnlyClone {
  do_fail: bool,
  should_fail: Arc<AtomicBool>,
}

impl<D> Failure<D> for FailOnGetReadOnlyClone
where
  D: Directory,
{
  fn eval_with_context(
    &mut self,
    _dir: &MockDirectoryWrapper<D>,
    context: &FailureContext,
  ) -> Result<()> {
    if self.should_fail.load(AtomicOrdering::SeqCst)
      && context.contains_method(ExecutionMethod::GetReadOnlyClone)
    {
      if cfg!(feature = "test_log_verbose") {
        println!("TEST: now fail; exc:");
      }
      self.should_fail.store(false, AtomicOrdering::SeqCst);
      return Err(LuceneError::io(Error::other(FakeIOException)));
    }
    Ok(())
  }

  fn set_do_fail(&mut self) {
    self.do_fail = true;
  }

  fn clear_do_fail(&mut self) {
    self.do_fail = false;
  }
}

/// Opening near-real-time readers repeatedly must still allow merges to make progress.
#[test]
fn test_too_many_segments() -> Result<()> {
  let mut random = random();
  let dir = DirEnum::for_test(ByteBuffersDirectory::new());
  // Don't use new_index_writer_config, because we need a "sane" merge policy:
  let mut iwc = IndexWriterConfig::with_analyzer(MockAnalyzer::new(&mut random))?;
  iwc.set_max_full_flush_merge_wait_millis(0);
  let w = IndexWriter::new(dir.clone(), iwc)?;

  // Flush one document per refresh for 500 iterations. Merges should keep the number of live
  // segments below 100.
  for i in 0..500 {
    let mut doc = Document::new();
    doc.add(StringField::from_string("id", i.to_string(), Store::No)?);
    w.add_document(doc)?;
    let r = directory_reader::open_from_writer(&w)?;
    let context = (&r).get_context()?;
    // Require fewer than 100 leaves after each refresh.
    assert!(context.leaves()?.len() < 100);
    r.close()?;
  }
  w.close()?;
  dir.close()
}

// LUCENE-5912 checks that reopening an NRT reader at a commit shares the unchanged segment readers.
#[test]
fn test_reopen_nrt_reader_on_commit() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let iwc = IndexWriterConfig::with_analyzer(MockAnalyzer::new(&mut random))?;
  let w = IndexWriter::new(dir.clone(), iwc)?;
  w.add_document(Document::new())?;

  // Start with a single-segment NRT reader.
  let r1 = directory_reader::open_from_writer(&w)?;
  let r1_context = (&r1).get_context()?;
  assert_eq!(1, r1_context.leaves()?.len());
  w.add_document(Document::new())?;
  w.commit()?;

  let commits = directory_reader::list_commits(dir.clone())?;
  assert_eq!(1, commits.len());
  let r2 = directory_reader::open_if_changed_with_commit(&r1, Some(&commits[0]))?
    .expect("commit should produce changed reader");
  let r2_context = (&r2).get_context()?;
  assert_eq!(2, r2_context.leaves()?.len());

  // Check identity of the shared segment reader, not just equality of its contents.
  assert!(Arc::ptr_eq(
    r1_context.leaves()?[0].reader(),
    r2_context.leaves()?[0].reader()
  ));
  r1.close()?;
  r2.close()?;
  w.close()?;
  Ok(())
}

#[test]
fn test_index_reader_writer_with_leaf_sorter() -> Result<()> {
  let mut random = random();
  let field_name = "field1";
  let asc_sort = random.random_bool(0.5);
  // Sort leaves without a value last in either direction.
  let missing_value: i64 = if asc_sort { i64::MAX } else { i64::MIN };

  // Order leaves by the minimum point for ascending order and by the maximum for descending order.
  let point_sorter = Arc::new(PointValueLeafSorter {
    asc_sort,
    field_name: field_name.to_string(),
    missing_value,
  });
  let leaf_sorter = {
    let s = Arc::clone(&point_sorter);
    Some(LeafSorter::Custom(Arc::new(move |a, b| s.compare(a, b))))
  };

  let num_docs = at_least(&mut random, 30);
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = IndexWriterConfig::new()?;
  iwc.set_leaf_sorter(leaf_sorter.clone());
  let writer = IndexWriter::new(dir.clone(), iwc)?;
  for i in 0..num_docs {
    let mut doc = Document::new();
    doc.add(LongPoint::new(
      field_name,
      [random.random_range(1..100) as i64],
    )?);
    writer.add_document(doc)?;
    if i > 0 && i % 10 == 0 {
      writer.flush()?;
    }
  }

  // Readers opened from the writer use the leaf sorter from its configuration.
  {
    let reader = directory_reader::open_from_writer(&writer)?;
    assert_leaves_sorted(&reader, &point_sorter)?;

    // Add values that should put the new leaf first.
    let first_value: i64 = if asc_sort { 0 } else { 100 };
    for _i in 0..10 {
      let mut doc = Document::new();
      doc.add(LongPoint::new(field_name, [first_value])?);
      writer.add_document(doc)?;
    }
    writer.commit()?;

    // Reopen to apply the leaf ordering to the new set of segments.
    let reader2 = directory_reader::open_if_changed(&reader)?.expect("reader should have changed");
    assert_leaves_sorted(&reader2, &point_sorter)?;
    reader.close()?;
    reader2.close()?;
  }

  // Supply the leaf sorter explicitly when opening the directory.
  {
    let reader = directory_reader::open_with_sorter::<_>(dir.clone(), leaf_sorter.clone())?;
    assert_leaves_sorted(&reader, &point_sorter)?;

    // Add values that should put the new leaf first.
    let first_value: i64 = if asc_sort { 0 } else { 100 };
    for _i in 0..10 {
      let mut doc = Document::new();
      doc.add(LongPoint::new(field_name, [first_value])?);
      writer.add_document(doc)?;
    }
    writer.commit()?;

    // Reopen to apply the leaf ordering to the new set of segments.
    let reader2 = directory_reader::open_if_changed(&reader)?.expect("reader should have changed");
    assert_leaves_sorted(&reader2, &point_sorter)?;
    reader.close()?;
    reader2.close()?;
  }

  // Wrapping the sorted reader in an AssertingDirectoryReader must preserve leaf order.
  {
    let reader = AssertingDirectoryReader::new(directory_reader::open_with_sorter::<_>(
      dir.clone(),
      leaf_sorter.clone(),
    )?)?;
    assert_leaves_sorted(&reader, &point_sorter)?;

    // Add values that should put the new leaf first.
    let first_value: i64 = if asc_sort { 0 } else { 100 };
    for _i in 0..10 {
      let mut doc = Document::new();
      doc.add(LongPoint::new(field_name, [first_value])?);
      writer.add_document(doc)?;
    }
    writer.commit()?;

    // Reopen to apply the leaf ordering to the new set of segments.
    let reader2 = directory_reader::open_if_changed(&reader)?.expect("reader should have changed");
    assert_leaves_sorted(&reader2, &point_sorter)?;
    reader.close()?;
    reader2.close()?;
  }

  // Verify the requested leaf order when opening a specific commit.
  {
    let commits = directory_reader::list_commits(dir.clone())?;
    let latest_commit = &commits[commits.len() - 1];
    let reader = StandardDirectoryReader::<DirEnum>::open(
      latest_commit.get_directory(),
      Some(latest_commit),
      leaf_sorter,
    )?;
    assert_leaves_sorted(&reader, &point_sorter)?;

    // Add values that should put the new leaf first.
    let first_value: i64 = if asc_sort { 0 } else { 100 };
    for _i in 0..10 {
      let mut doc = Document::new();
      doc.add(LongPoint::new(field_name, [first_value])?);
      writer.add_document(doc)?;
    }
    writer.commit()?;

    // Reopen to apply the leaf ordering to the new set of segments.
    let reader2 = directory_reader::open_if_changed(&reader)?.expect("reader should have changed");
    assert_leaves_sorted(&reader2, &point_sorter)?;
    reader.close()?;
    reader2.close()?;
  }

  writer.close()?;
  Ok(())
}

/// Assert that the leaf readers of the provided directory reader are sorted
/// according to the provided `leaf_sorter`.
fn assert_leaves_sorted<DR>(reader: &DR, sorter: &PointValueLeafSorter) -> Result<()>
where
  DR: DirectoryReader,
{
  let context = reader.get_context()?;
  let leaves = context.leaves()?;
  let mut expected: Vec<_> = leaves.iter().map(|l| l.reader()).collect();
  expected.sort_by(|a, b| sorter.compare(a, b).unwrap().cmp(&0));
  for (i, leaf) in leaves.iter().enumerate() {
    assert!(
      std::ptr::eq(leaf.reader(), expected[i]),
      "leaf readers not sorted at index {}",
      i
    );
  }
  Ok(())
}

#[derive(Clone)]
pub struct PointValueLeafSorter {
  asc_sort: bool,
  field_name: String,
  missing_value: i64,
}

impl PointValueLeafSorter {
  fn sort_key<LR>(&self, reader: &LR) -> Result<i64>
  where
    LR: LeafReader,
  {
    let result = (|| -> Result<i64> {
      let Some(points) = reader.get_point_values(&self.field_name)? else {
        return Ok(self.missing_value);
      };
      let sort_value = if self.asc_sort {
        points.get_min_packed_value()?
      } else {
        points.get_max_packed_value()?
      };
      Ok(
        sort_value
          .map(|value| LongPoint::decode_dimension(&value, 0))
          .unwrap_or(self.missing_value),
      )
    })();
    Ok(result.unwrap_or(self.missing_value))
  }
}

impl<LR> Comparator<LR> for PointValueLeafSorter
where
  LR: LeafReader,
{
  const TYPE: &'static str = "PointValueLeafSorter";

  fn compare(&self, a: &LR, b: &LR) -> Result<i32> {
    let ord = self.sort_key(a)?.cmp(&self.sort_key(b)?);
    let ord = if self.asc_sort { ord } else { ord.reverse() };

    Ok(match ord {
      Ordering::Less => -1,
      Ordering::Equal => 0,
      Ordering::Greater => 1,
    })
  }
}
struct CountingWarmer {
  warm_count: Arc<AtomicUsize>,
}

impl<D> IndexReaderWarmer<D> for CountingWarmer
where
  D: Directory,
{
  fn warm(&self, _reader: &DefaultLeafReader<D>) -> Result<()> {
    self.warm_count.fetch_add(1, AtomicOrdering::SeqCst);
    Ok(())
  }
}

struct AssertingTermWarmer {
  did_warm: Arc<AtomicBool>,
}

impl<D> IndexReaderWarmer<D> for AssertingTermWarmer
where
  D: Directory + 'static,
{
  fn warm(&self, reader: &DefaultLeafReader<D>) -> Result<()> {
    let searcher = index_searcher::from_reader(reader.clone())?;
    let count = searcher.count(TermQuery::new(Term::from_text("foo", "bar")))?;
    assert_eq!(20, count);
    self.did_warm.store(true, AtomicOrdering::SeqCst);
    Ok(())
  }
}

struct SmswInfoStream {
  did_warm: Arc<AtomicBool>,
}

impl CloseableRef for SmswInfoStream {
  fn close(&self) -> Result<()> {
    Ok(())
  }
}

impl InfoStream for SmswInfoStream {
  fn message(&self, component: &str, _message: &str) -> Result<()> {
    if component == "SMSW" {
      self.did_warm.store(true, AtomicOrdering::SeqCst);
    }
    Ok(())
  }

  fn is_enabled(&self, _component: &str) -> bool {
    true
  }
}
