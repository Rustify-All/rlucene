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
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::error::lucene_error::Result;

/// The policy for breaking text into fragments for the [`Highlighter`](super::highlighter::Highlighter)
/// to consider.
/// A sophisticated implementation might detect sentence boundaries.
pub trait Fragmenter<S = ()> {
  /// Initializes the fragmenter with the original text and the stream to be
  /// fragmented. Register attributes here and read their values in
  /// [`is_new_fragment`](Self::is_new_fragment).
  fn start<TS: TokenStream + ?Sized>(&mut self, original_text: &str, token_stream: &mut TS);

  /// Tests whether the current token should start a new
  /// [`TextFragment`](super::text_fragment::TextFragment). The stream passed to
  /// [`start`](Self::start) has advanced to a new token before each call.
  /// Borrow the current attributes and the highlighter's scorer for this call.
  /// The span fragmenter needs the terms populated by the scorer's initialization.
  fn is_new_fragment<A: TokenStreamAttributes + ?Sized>(
    &mut self,
    attributes: &A,
    scorer: &S,
  ) -> Result<bool>;
}
