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
use crate::core::index::codec_reader::CodecReader;
use crate::core::index::merge_policy::OneMerge;
use crate::core::index::merge_scheduler::{MergeScheduler, MergeSource};
use crate::core::index::merge_trigger::MergeTrigger;
use crate::core::search::task_executor::TaskExecutor;
use crate::core::store::directory::Directory;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::sync::Arc;
/// A [`MergeScheduler`] that returns without taking or executing pending merges.
/// The directory passes through unchanged and no intra-merge executor is available.
///
/// Pair it with [`NoMergePolicy`](crate::core::index::no_merge_policy::NoMergePolicy)
/// to avoid selecting merges of existing segments as well. Codec-reader imports
/// require a scheduler that actually executes the reader merge plan.
pub struct NoMergeScheduler;
impl Default for NoMergeScheduler {
  fn default() -> Self {
    Self::new()
  }
}

impl NoMergeScheduler {
  pub fn new() -> Self {
    Self
  }
}

impl CloseableRef for NoMergeScheduler {}

impl MergeScheduler for NoMergeScheduler {
  fn merge<MS, D>(&self, _merge_source: MS, _trigger: MergeTrigger) -> Result<()>
  where
    MS: MergeSource<D> + Clone + 'static,
    D: Directory + 'static,
    OneMerge<D, MS::Reader>: Send + 'static,
  {
    Ok(())
  }

  type Directory<D>
    = D
  where
    D: Directory;

  fn wrap_for_merge<D>(&self, in_: D) -> Result<Self::Directory<D>>
  where
    D: Directory,
  {
    Ok(in_)
  }

  fn get_intra_merge_executor<D, CR>(&self, _merge: &OneMerge<D, CR>) -> Result<Arc<TaskExecutor>>
  where
    D: Directory,
    CR: CodecReader,
  {
    Err(LuceneError::unsupported_operation(
      "NoMergeScheduler does not support merges",
    ))
  }
}
