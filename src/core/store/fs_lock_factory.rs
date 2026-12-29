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
use std::path::Path;

use crate::core::store::NativeFSLockFactory;
use crate::core::store::lock_factory::LockFactory;
use crate::core::util::error::lucene_error::Result;

/// Filesystem locking operations for a directory identified by its path.
pub trait FSLockFactory: LockFactory {
  /// Acquires `lock_name` through this factory's filesystem locking mechanism.
  fn obtain_lock(&self, directory: &Path, lock_name: &str) -> Result<Self::Lock> {
    self.obtain_fs_lock(directory, lock_name)
  }

  /// Acquires the lock named `lock_name` in `directory`.
  ///
  /// Returns an error if the lock cannot be obtained.
  fn obtain_fs_lock(&self, directory: &Path, lock_name: &str) -> Result<Self::Lock>;
}

/// Returns the default filesystem locking implementation, [`NativeFSLockFactory`].
pub(crate) fn get_default() -> NativeFSLockFactory {
  NativeFSLockFactory::new()
}
