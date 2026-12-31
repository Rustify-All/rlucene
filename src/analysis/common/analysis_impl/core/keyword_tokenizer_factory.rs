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
use super::keyword_tokenizer::KeywordTokenizer;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::standard::standard_tokenizer::MAX_TOKEN_LENGTH_LIMIT;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::HashMap;

/// Creates a [`KeywordTokenizer`] that reads the whole input as a single token. The optional
/// `maxTokenLen` sets the initial buffer size, defaulting to 256. Values from 1 through 1,048,576
/// are accepted. Longer input grows the buffer.
#[derive(Debug)]
pub struct KeywordTokenizerFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  max_token_len: i32,
}

impl KeywordTokenizerFactory {
  /// Service name.
  pub const NAME: &'static str = "keyword";

  /// Consumes the optional initial buffer size and rejects unknown parameters.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let max_token_len =
      AbstractAnalysisFactory::get_int(args, "maxTokenLen", KeywordTokenizer::DEFAULT_BUFFER_SIZE)?;
    if max_token_len > MAX_TOKEN_LENGTH_LIMIT as i32 || max_token_len <= 0 {
      return Err(LuceneError::illegal_argument(format!(
        "maxTokenLen must be greater than 0 and less than {MAX_TOKEN_LENGTH_LIMIT} passed: {max_token_len}"
      )));
    }
    if !args.is_empty() {
      let unknown = args
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(", ");
      return Err(LuceneError::illegal_argument(format!(
        "Unknown parameters: {{{unknown}}}"
      )));
    }
    Ok(Self {
      base,
      max_token_len,
    })
  }

  /// The argument-free service loader constructor is unsupported.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenizerFactory for KeywordTokenizerFactory {
  type Stream = KeywordTokenizer;

  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    KeywordTokenizer::with_att_and_buffer_size(att, self.max_token_len)
  }
}
