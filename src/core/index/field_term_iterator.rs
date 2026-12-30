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
use crate::core::util::bytes_ref_iterator::BytesRefIterator;

/// Iterates over terms across multiple fields. Check [`Self::field`] after each
/// successful [`next()`](BytesRefIterator::next). Compare field names by value
/// with `==`. Iterators may reuse the storage behind the borrowed name.
pub trait FieldTermIterator: BytesRefIterator {
  /// Returns the field of the current term. Only call this while positioned on a term.
  fn field(&self) -> &str;

  /// Returns the deletion generation associated with the current term. When merging
  /// term streams, the generation can identify the source of the current term.
  fn del_gen(&self) -> i64;
}
