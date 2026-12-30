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
use std::sync::Arc;

pub(crate) trait IntSet {
  /// Borrows the shared vector of set members. The first [`Self::size`]
  /// entries are valid. Cloning the `Arc` retains a snapshot even if the
  /// mutable set later changes.
  fn get_array(&mut self) -> &Arc<Vec<i32>>;

  /// Returns the number of distinct members, at most the length of the
  /// vector returned by [`Self::get_array`].
  fn size(&self) -> usize;

  /// Returns the 64-bit hash of the set for tests.
  #[cfg(test)]
  fn long_hash_code(&mut self) -> i64;
}
