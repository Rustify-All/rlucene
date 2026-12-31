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
//! Character n-gram tokenizers and filters for leading or overlapping grams.

pub mod edge_n_gram_filter_factory;
pub mod edge_n_gram_token_filter;
pub mod edge_n_gram_tokenizer;
pub mod edge_n_gram_tokenizer_factory;
pub mod n_gram_filter_factory;
pub mod n_gram_token_filter;
pub mod n_gram_tokenizer;
pub mod n_gram_tokenizer_factory;

use crate::core::util::error::lucene_error::{LuceneError, Result};

/// A validated inclusive range shared by the two filters and their factories.
#[derive(Clone, Copy, Debug)]
struct GramRange {
  min: usize,
  max: usize,
}

impl GramRange {
  fn new(min: i32, max: i32) -> Result<Self> {
    if min < 1 {
      return Err(LuceneError::illegal_argument(
        "minGram must be greater than zero",
      ));
    }
    if min > max {
      return Err(LuceneError::illegal_argument(
        "minGram must not be greater than maxGram",
      ));
    }
    Ok(Self {
      min: min as usize,
      max: max as usize,
    })
  }
}
