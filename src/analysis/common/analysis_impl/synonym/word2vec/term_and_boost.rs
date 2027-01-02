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
use crate::core::index::BytesRef;

/// A candidate synonym paired with the similarity score returned by the vector search.
#[derive(Clone, Debug)]
pub struct TermAndBoost {
  /// Owned bytes of the candidate term.
  pub term: BytesRef<Vec<u8>>,
  /// Similarity score used to select this neighbor.
  pub boost: f32,
}

impl TermAndBoost {
  /// Copies only the active byte range of `term` so the result can outlive the model lookup.
  pub fn new(term: &BytesRef<Vec<u8>>, boost: f32) -> Self {
    Self {
      term: BytesRef::from_bytes(term.as_byte_slice().to_vec()),
      boost,
    }
  }
}
