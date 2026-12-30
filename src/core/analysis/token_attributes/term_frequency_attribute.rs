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
use crate::core::util::attribute::Attribute;
use crate::core::util::error::lucene_error::Result;

/// The number of occurrences contributed by the current token to the
/// term's frequency in this document. The default is one.
///
/// A value other than one requires
/// [`IndexOptions::DocsAndFreqs`](crate::core::index::index_options::IndexOptions::DocsAndFreqs).
/// Postings must store frequencies and omit positions. Term vectors, if
/// enabled, must omit both positions and offsets. The default value is
/// compatible with the other index options.
pub trait TermFrequencyAttribute: Attribute {
  #[cfg(any(test, debug_assertions))]
  const ATTRIBUTE_NAME: &'static str = NAME;

  /// Sets the frequency contributed by this token. The packed
  /// implementation rejects values below one.
  fn set_term_frequency(&mut self, term_frequency: i32) -> Result<()>;

  /// Returns the custom term frequency.
  fn get_term_frequency(&self) -> i32;
}

pub const NAME: &str = "TermFrequencyAttribute";
