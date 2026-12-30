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
use crate::core::index::index_commit::IndexCommit;
use crate::core::index::index_deletion_policy::IndexDeletionPolicy;
use crate::core::util::error::lucene_error::Result;
use std::fmt::{Display, Formatter};
/// Default [`IndexDeletionPolicy`]. On startup and after each commit, mark all but the newest
/// commit for deletion. Files still referenced by another commit or reader can outlive it.
pub struct KeepOnlyLastCommitDeletionPolicy;

impl Display for KeepOnlyLastCommitDeletionPolicy {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", std::any::type_name::<Self>())
  }
}

impl<IC> IndexDeletionPolicy<IC> for KeepOnlyLastCommitDeletionPolicy
where
  IC: IndexCommit + Clone,
{
  /// Applies the same retention policy when the writer opens.
  fn on_init(&self, commits: &[IC]) -> Result<()> {
    // An index maintained by this policy normally opens with just its latest commit.
    self.on_commit(commits)
  }

  /// Marks every commit except the last one in the ordered list for deletion.
  fn on_commit(&self, commits: &[IC]) -> Result<()> {
    // Normally we see the previous and the new commit. Also handle an empty list or older
    // commits left by another policy.
    let size = commits.len().saturating_sub(1);
    for commit in commits.iter().take(size) {
      commit.delete()?;
    }
    Ok(())
  }
}
