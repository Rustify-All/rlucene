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
/// A participant in a two-phase commit. The caller coordinates preparation, publication
/// and cleanup across participants. This trait does not run a coordinator.
pub trait TwoPhaseCommit {
  /// Prepares as much work as possible without publishing the changes. If preparation
  /// fails, the coordinator should call [`Self::rollback`] on the participants to discard
  /// uncommitted changes.
  fn prepare_commit(&self) -> Result<i64>;

  /// Publishes the prepared changes. Keep this phase short by doing most work in
  /// [`Self::prepare_commit`]. A successful result means this participant has finished
  /// committing to its underlying storage.
  fn commit(&self) -> Result<i64>;

  /// Discards uncommitted changes since the last successful commit. The coordinator can
  /// request cleanup after either phase fails. Rollback does not undo an already published
  /// commit on another participant.
  fn rollback(&self) -> Result<()>;
}
