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
use crate::core::index::concurrent_merge_scheduler::{
  ConcurrentMergeScheduler, ConcurrentMergeSchedulerBase, ConcurrentMergeSchedulerDefaults,
};
use crate::core::util::error::lucene_error::{
  CaughtResult, CaughtResultExt, LuceneError, LuceneErrorKind, Result,
};

#[allow(dead_code)] // for quick search
struct TestIndexFileDeleter;

#[derive(Clone, Default)]
pub struct FakeFailConcurrentMergeScheduler;

impl ConcurrentMergeSchedulerBase for FakeFailConcurrentMergeScheduler {
  fn handle_merge_exception(
    &self,
    scheduler: &ConcurrentMergeScheduler,
    result: CaughtResult,
  ) -> Result<()> {
    let error = result
      .caught_failure("panic in merge thread")
      .ok_or_else(|| LuceneError::illegal_argument("merge result must contain a failure"))?;
    // Only the injected failure may be ignored, whether direct or suppressed.
    if matches!(error.kind(), LuceneErrorKind::IllegalState(_)) && error.to_string() == "fake fail"
    {
      // Ignore the failure injected directly by the test.
      Ok(())
    } else if error.is_illegal_state_error()
      && error
        .get_suppressed()?
        .is_some_and(|cause| cause.to_string() == "fake fail")
    {
      // The injected failure was attached to the outer error.
      Ok(())
    } else {
      ConcurrentMergeSchedulerDefaults::handle_merge_exception(scheduler, result)
    }
  }
}
