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
use strum_macros::{EnumCount, FromRepr};

/// Describes how an
/// [`IndexableField`](crate::core::index::indexable_field::IndexableField) should be
/// inverted for indexing terms and postings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Ord, PartialOrd, FromRepr, Hash, EnumCount)]
#[repr(u8)]
pub enum InvertableType {
  /// Indexes the bytes returned by
  /// [`IndexableField::binary_value`](crate::core::index::indexable_field::IndexableField::binary_value)
  /// as one term occurrence. Supply multiple fields for multiple values.
  /// When frequencies are indexed, repeated occurrences of the same term
  /// contribute to its frequency in the document.
  ///
  /// The field must supply bytes and disable tokenization. Positions,
  /// offsets and term-vector payloads require [`Self::TokenStream`].
  BINARY,

  /// The field should be inverted through its
  /// [`IndexableField::token_stream()`](crate::core::index::indexable_field::IndexableField::token_stream).
  TokenStream,
}
