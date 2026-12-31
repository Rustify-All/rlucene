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
use crate::core::util::error::lucene_error::Result;

#[allow(dead_code)] // for quick search
struct TestMergeSchedulerExternal;

#[test]
#[ignore = "Java-only: Rust has no Java protected/package merge-scheduler access boundary"]
fn test_subclass_concurrent_merge_scheduler() -> Result<()> {
  test_not_required_in_rust_lucene!();
}

#[test]
fn test_custom_merge_scheduler() -> Result<()> {
  use crate::core::document::document::Document;
  use crate::core::index::index_writer::IndexWriter;
  use crate::core::index::index_writer_config::IndexWriterConfig;
  use crate::core::index::two_phase_commit::TwoPhaseCommit;
  use crate::core::store::ByteBuffersDirectory;
  use crate::core::store::directory::DirEnum;
  use crate::core::util::close::CloseableRef;
  use crate::test_framework::core::index::test_add_indexes::CountingSerialMergeScheduler;

  // Use a custom scheduler registered with the test build's MergeSchedulerEnum.
  let dir = DirEnum::for_test(ByteBuffersDirectory::new());
  let scheduler = CountingSerialMergeScheduler::default();
  let mut config = IndexWriterConfig::new()?;
  config.set_merge_scheduler(scheduler.clone());
  let writer = IndexWriter::new(dir.clone(), config)?;
  for _ in 0..2 {
    writer.add_document(Document::new())?;
    writer.commit()?;
  }
  writer.force_merge(1)?;
  assert_eq!(1, scheduler.explicit_merges());
  writer.close()?;
  dir.close()
}
