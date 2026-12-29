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
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::error::lucene_error::Result;

const DEFAULT_FRAGMENT_SIZE: i32 = 100;

/// A [`Fragmenter`] that breaks text into equal-sized fragments without regard for
/// sentence boundaries.
pub struct SimpleFragmenter {
  current_num_frags: i32,
  fragment_size: i32,
}

impl SimpleFragmenter {
  pub fn new() -> Self {
    Self::with_fragment_size(DEFAULT_FRAGMENT_SIZE)
  }

  /// Sets the size of each fragment in characters.
  pub fn with_fragment_size(fragment_size: i32) -> Self {
    Self {
      current_num_frags: 0,
      fragment_size,
    }
  }

  /// Returns the size of each fragment in characters.
  pub fn get_fragment_size(&self) -> i32 {
    self.fragment_size
  }

  /// Sets the size of each fragment in characters.
  pub fn set_fragment_size(&mut self, size: i32) {
    self.fragment_size = size;
  }
}

impl<S> Fragmenter<S> for SimpleFragmenter {
  // See Fragmenter::start.
  fn start<TS: TokenStream + ?Sized>(&mut self, _original_text: &str, stream: &mut TS) {
    stream
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::Offset]);
    self.current_num_frags = 1;
  }

  // See Fragmenter::is_new_fragment.
  fn is_new_fragment<A: TokenStreamAttributes + ?Sized>(
    &mut self,
    attributes: &A,
    _scorer: &S,
  ) -> Result<bool> {
    let is_new_frag =
      attributes.end_offset()? >= self.fragment_size.wrapping_mul(self.current_num_frags);
    if is_new_frag {
      self.current_num_frags = self.current_num_frags.wrapping_add(1);
    }
    Ok(is_new_frag)
  }
}

impl Default for SimpleFragmenter {
  fn default() -> Self {
    Self::new()
  }
}
