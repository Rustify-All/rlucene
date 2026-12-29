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
use crate::core::store::SimpleFSLockFactory;
use crate::core::store::directory::DirEnum;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::store::base_lock_factory_test_case::BaseLockFactoryTestCase;
use crate::test_framework::core::util::lucene_test_case::{
  new_fs_directory_with_lock_factory, random,
};
use std::path::PathBuf;

/// Simple tests for SimpleFSLockFactory
#[allow(dead_code)] // for quick search
struct TestSimpleFSLockFactory;

impl BaseLockFactoryTestCase for TestSimpleFSLockFactory {
  type Directory = DirEnum;

  fn get_directory<R>(&self, random: &mut R, path: PathBuf) -> Result<Self::Directory>
  where
    R: rand::Rng + ?Sized,
  {
    new_fs_directory_with_lock_factory(random, path, SimpleFSLockFactory::new())
  }
}

mod simple_fs_lock_factory_tests {
  use crate::core::store::directory::Directory;
  use crate::core::store::lock::Lock;
  use crate::core::util::close::{Closeable, CloseableRef};
  use crate::core::util::error::lucene_error::Result;
  use crate::test::core::store::test_simple_fs_lock_factory::run_case;
  use crate::test_framework::core::store::base_lock_factory_test_case::BaseLockFactoryTestCase;
  use crate::test_framework::core::util::lucene_test_case::create_temp_dir;

  /// Verifies that `ensure_valid` fails after deleting the lock file.
  #[test]
  fn test_delete_lock_file() -> Result<()> {
    run_case(|case, random| {
      let temp_dir = create_temp_dir()?;
      let dir = case.get_directory(random, temp_dir.path().to_path_buf())?;
      let lock = dir.obtain_lock("test.lock")?;
      lock.ensure_valid()?;

      dir.delete_file("test.lock")?;

      assert!(lock.ensure_valid().is_err());
      // Clean up the now-invalid lock. The missing file can make `close` fail.
      let _ = lock.close();

      let dir = dir;
      dir.close()?;
      Ok(())
    })
  }
}

mod base_lock_factory_test_case_tests {
  use crate::core::util::error::lucene_error::Result;
  use crate::test::core::store::test_simple_fs_lock_factory::run_case;
  use crate::test_framework::core::store::base_lock_factory_test_case::BaseLockFactoryTestCase;

  #[test]
  fn test_basics() -> Result<()> {
    run_case(|case, random| case.test_basics(random))
  }

  #[test]
  fn test_double_close() -> Result<()> {
    run_case(|case, random| case.test_double_close(random))
  }

  #[test]
  fn test_valid_after_acquire() -> Result<()> {
    run_case(|case, random| case.test_valid_after_acquire(random))
  }

  #[test]
  fn test_invalid_after_close() -> Result<()> {
    run_case(|case, random| case.test_invalid_after_close(random))
  }

  #[test]
  fn test_obtain_concurrently() -> Result<()> {
    run_case(|case, random| case.test_obtain_concurrently(random))
  }

  #[test]
  fn test_stress_locks() -> Result<()> {
    run_case(|case, random| case.test_stress_locks(random))
  }
}

fn run_case<F>(f: F) -> Result<()>
where
  F: FnOnce(&TestSimpleFSLockFactory, &mut rand::prelude::StdRng) -> Result<()>,
{
  let mut random = random();
  let case = TestSimpleFSLockFactory;
  f(&case, &mut random)
}
