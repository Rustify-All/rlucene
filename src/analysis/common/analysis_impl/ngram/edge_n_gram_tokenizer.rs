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
use super::n_gram_tokenizer::{NGramTokenizer, NGramTokenizerBase};
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;

pub const DEFAULT_MAX_GRAM_SIZE: i32 = 1;
pub const DEFAULT_MIN_GRAM_SIZE: i32 = 1;

/// Emits grams starting at the leading edge of each run of token characters.
pub struct EdgeNGramTokenizer;

impl EdgeNGramTokenizer {
  pub fn new(min_gram: i32, max_gram: i32) -> Result<NGramTokenizer<Self>> {
    NGramTokenizer::with_edges_only(min_gram, max_gram, true, Self)
  }

  pub fn with_att(att: Attributes, min_gram: i32, max_gram: i32) -> Result<NGramTokenizer<Self>> {
    NGramTokenizer::with_att_and_edges_only(att, min_gram, max_gram, true, Self)
  }
}

impl NGramTokenizerBase for EdgeNGramTokenizer {}
