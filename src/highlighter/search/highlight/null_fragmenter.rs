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
use super::fragmenter::Fragmenter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::error::lucene_error::Result;

/// A [`Fragmenter`] that leaves the text intact. Useful for highlighting the entire
/// content of a document or field.
#[derive(Default)]
pub struct NullFragmenter;

impl NullFragmenter {
  pub fn new() -> Self {
    Self
  }
}

impl<S> Fragmenter<S> for NullFragmenter {
  fn start<TS: TokenStream + ?Sized>(&mut self, _text: &str, _token_stream: &mut TS) {}

  fn is_new_fragment<A: TokenStreamAttributes + ?Sized>(
    &mut self,
    _attributes: &A,
    _scorer: &S,
  ) -> Result<bool> {
    Ok(false)
  }
}
