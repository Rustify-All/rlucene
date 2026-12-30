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
use crate::analysis::common::analysis_impl::util::unicode_props::{
  UnicodeProps, UnicodeWhitespaceBits,
};
use crate::core::analysis::util::char_tokenizer::{CharTokenizer, CharTokenizerBase};
use crate::core::util::attribute_source::Attributes;
use crate::core::util::bits::Bits;
use crate::core::util::error::lucene_error::Result;

/// Divides text into runs of characters outside the Unicode White_Space set.
pub struct UnicodeWhitespaceTokenizer {
  whitespace: &'static UnicodeWhitespaceBits,
}

impl Default for UnicodeWhitespaceTokenizer {
  fn default() -> Self {
    Self {
      whitespace: UnicodeProps::WHITESPACE,
    }
  }
}

impl UnicodeWhitespaceTokenizer {
  /// Creates a tokenizer with default attributes and token length.
  pub fn new() -> Result<CharTokenizer<Self>> {
    CharTokenizer::new(Self::default())
  }

  /// Creates a tokenizer with the supplied attributes.
  pub fn with_att(att: Attributes) -> Result<CharTokenizer<Self>> {
    CharTokenizer::with_att(att, Self::default())
  }

  /// Creates a tokenizer with a maximum token length in UTF-16 code units.
  pub fn with_max_token_len_and_att(
    att: Attributes,
    max_token_len: usize,
  ) -> Result<CharTokenizer<Self>> {
    CharTokenizer::with_max_token_len(att, max_token_len, Self::default())
  }
}

impl CharTokenizerBase for UnicodeWhitespaceTokenizer {
  #[inline]
  fn is_token_char(&self, c: &char) -> bool {
    !expect_invariant!(
      self.whitespace.get(*c as usize),
      "the generated whitespace bit set is immutable and contains every indexed sparse block"
    )
  }
}
