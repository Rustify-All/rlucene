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
use crate::core::util::core_helper::CoreHelper;
use std::fmt::{self, Display, Formatter};
use std::ops::Deref;
use std::rc::Rc;

/// Low-level information about a scored section of a document.
/// Returned fragments share the finished marked-up text.
pub struct TextFragment<T = Rc<String>> {
  marked_up_text: T,
  frag_num: usize,
  // UTF-8 byte boundaries in the marked-up text.
  text_start_pos: usize,
  pub(super) text_end_pos: usize,
  score: f32,
}

impl<T> TextFragment<T> {
  /// Starts a fragment at a byte boundary in the marked-up text.
  pub fn new(marked_up_text: T, text_start_pos: usize, frag_num: usize) -> Self {
    Self {
      marked_up_text,
      frag_num,
      text_start_pos,
      text_end_pos: 0,
      score: 0.0,
    }
  }

  pub(super) fn set_score(&mut self, score: f32) {
    self.score = score;
  }

  pub fn get_score(&self) -> f32 {
    self.score
  }

  /// Merges the second fragment into this one.
  pub fn merge(&mut self, frag2: &Self) {
    self.text_end_pos = frag2.text_end_pos;
    self.score = CoreHelper::max_f32(self.score, frag2.score);
  }

  /// Returns true if this fragment follows the supplied fragment.
  pub fn follows(&self, fragment: &Self) -> bool {
    self.text_start_pos == fragment.text_end_pos
  }

  /// Returns the fragment sequence number.
  pub fn get_frag_num(&self) -> usize {
    self.frag_num
  }

  pub(super) fn with_marked_up_text<U>(&self, marked_up_text: U) -> TextFragment<U> {
    TextFragment {
      marked_up_text,
      frag_num: self.frag_num,
      text_start_pos: self.text_start_pos,
      text_end_pos: self.text_end_pos,
      score: self.score,
    }
  }
}

impl<T> Display for TextFragment<T>
where
  T: Deref,
  T::Target: AsRef<str>,
{
  /// Returns the marked-up text for this fragment.
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    let text = self.marked_up_text.deref().as_ref();
    f.write_str(&text[self.text_start_pos..self.text_end_pos])
  }
}
