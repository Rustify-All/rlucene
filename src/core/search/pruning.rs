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
/// Controls how
/// [`LeafFieldComparator`](crate::core::search::leaf_field_comparator::LeafFieldComparator)
/// skips documents.
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default)]
pub enum Pruning {
  /// Not allowed to skip documents.
  #[default]
  None,
  /// May skip hits strictly before the paging boundary or strictly after the
  /// queue bottom. Ties may still be decided by another sort key.
  GreaterThan,
  /// May also skip ties with the bottom. A single numeric sort with a full
  /// queue can tighten the paging bound to exclude ties there as well.
  GreaterThanOrEqualTo,
}
