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
use crate::core::analysis::character::Character;
use crate::core::analysis::util::char_tokenizer::{CharTokenizer, CharTokenizerBase};
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;

/// Forms tokens from adjacent Unicode letters, splitting at nonletters and at the configured
/// length threshold. This works for many European languages but can join words in scripts where
/// adjacent letters span several words.
pub struct LetterTokenizer;

impl LetterTokenizer {
  /// Creates a tokenizer with default attributes and token length.
  pub fn new() -> Result<CharTokenizer<Self>> {
    CharTokenizer::new(Self)
  }

  /// Creates a tokenizer with the supplied attributes.
  pub fn with_att(att: Attributes) -> Result<CharTokenizer<Self>> {
    CharTokenizer::with_att(att, Self)
  }

  /// Uses the supplied attributes and length threshold. The limit must be in `1..=1_048_576`
  /// UTF-16 units. It is checked after adding a complete character, so a surrogate pair can carry
  /// a token one unit past the limit.
  pub fn with_max_token_len_and_att<N: TryInto<usize> + Copy + std::fmt::Display>(
    att: Attributes,
    max_token_len: N,
  ) -> Result<CharTokenizer<Self>> {
    CharTokenizer::with_max_token_len(att, max_token_len, Self)
  }
}

impl CharTokenizerBase for LetterTokenizer {
  // Only characters in the Unicode letter categories belong to a token.
  #[inline]
  fn is_token_char(&self, c: &char) -> bool {
    Character::is_letter(*c)
  }
}
