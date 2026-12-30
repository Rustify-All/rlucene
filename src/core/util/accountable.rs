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
use std::rc::Rc;
use std::sync::Arc;
/// Reports the estimated RAM usage of a value and its resources.
///
/// # Note
/// This is an internal API.
pub trait Accountable {
  /// Returns the memory usage in bytes. The result must be nonnegative.
  fn ram_bytes_used(&self) -> Result<i64>;

  /// Returns a snapshot of references to child resources, empty by default.
  /// The snapshot fixes membership. A child’s reported memory use can still change.
  fn get_child_resources(&self) -> Vec<&dyn Accountable> {
    vec![]
  }
}

impl<T> Accountable for Rc<T>
where
  T: Accountable + ?Sized,
{
  fn ram_bytes_used(&self) -> Result<i64> {
    (**self).ram_bytes_used()
  }

  fn get_child_resources(&self) -> Vec<&dyn Accountable> {
    (**self).get_child_resources()
  }
}

impl<T> Accountable for Arc<T>
where
  T: Accountable + ?Sized,
{
  fn ram_bytes_used(&self) -> Result<i64> {
    (**self).ram_bytes_used()
  }

  fn get_child_resources(&self) -> Vec<&dyn Accountable> {
    (**self).get_child_resources()
  }
}
