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
use super::formatter::Formatter;
use super::token_group::TokenGroup;
use std::borrow::Cow;

const DEFAULT_PRE_TAG: &str = "<B>";
const DEFAULT_POST_TAG: &str = "</B>";

/// A simple [`Formatter`] that highlights terms with opening and closing tags.
pub struct SimpleHTMLFormatter {
  pre_tag: String,
  post_tag: String,
}

impl SimpleHTMLFormatter {
  pub fn with_tags<P: Into<String>, Q: Into<String>>(pre_tag: P, post_tag: Q) -> Self {
    Self {
      pre_tag: pre_tag.into(),
      post_tag: post_tag.into(),
    }
  }

  /// Uses HTML `<B>` tags to mark up terms by default.
  pub fn new() -> Self {
    Self::with_tags(DEFAULT_PRE_TAG, DEFAULT_POST_TAG)
  }
}

impl Formatter for SimpleHTMLFormatter {
  // See Formatter::highlight_term.
  fn highlight_term<'a>(
    &mut self,
    original_text: &'a str,
    token_group: &TokenGroup,
  ) -> Cow<'a, str> {
    if token_group.get_total_score() <= 0.0 {
      return Cow::Borrowed(original_text);
    }

    // Allocate enough space up front to avoid reallocations during appends.
    let mut return_buffer =
      String::with_capacity(self.pre_tag.len() + original_text.len() + self.post_tag.len());
    return_buffer.push_str(&self.pre_tag);
    return_buffer.push_str(original_text);
    return_buffer.push_str(&self.post_tag);
    Cow::Owned(return_buffer)
  }
}

impl Default for SimpleHTMLFormatter {
  fn default() -> Self {
    Self::new()
  }
}
