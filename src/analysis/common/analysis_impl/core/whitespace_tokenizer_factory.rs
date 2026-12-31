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
use super::unicode_whitespace_tokenizer::UnicodeWhitespaceTokenizer;
use super::whitespace_tokenizer::WhitespaceTokenizer;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::standard::standard_tokenizer::MAX_TOKEN_LENGTH_LIMIT;
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::analysis::util::char_tokenizer::DEFAULT_MAX_WORD_LEN;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::HashMap;

/// Creates whitespace tokenizers. The default `rule=java` uses `Character.isWhitespace`
/// semantics. Set `rule=unicode` to split on Unicode `White_Space` instead. The optional
/// `maxTokenLen` defaults to 255 UTF-16 units and accepts 1 through 1,048,576. For example, use
/// `rule=unicode` with `maxTokenLen=256`.
#[derive(Debug)]
pub struct WhitespaceTokenizerFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  rule: String,
  max_token_len: usize,
}

impl WhitespaceTokenizerFactory {
  /// Service name.
  pub const NAME: &'static str = "whitespace";
  /// Java Character.isWhitespace rules.
  pub const RULE_JAVA: &'static str = "java";
  /// Unicode White_Space property.
  pub const RULE_UNICODE: &'static str = "unicode";
  const RULE_NAMES: [&'static str; 2] = [Self::RULE_JAVA, Self::RULE_UNICODE];

  /// Consumes recognized configuration entries and rejects unknown parameters.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let rule = AbstractAnalysisFactory::get(args, "rule", &Self::RULE_NAMES, Self::RULE_JAVA)?;
    let max_token_len =
      AbstractAnalysisFactory::get_int(args, "maxTokenLen", DEFAULT_MAX_WORD_LEN as i32)?;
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
      rule,
      max_token_len: max_token_len as usize,
    })
  }

  /// The argument-free service loader constructor is unsupported.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenizerFactory for WhitespaceTokenizerFactory {
  type Stream = AnalyzerTokenStreams;

  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    if self.rule == Self::RULE_JAVA {
      return Ok(WhitespaceTokenizer::with_max_token_len_and_att(att, self.max_token_len)?.into());
    }
    debug_assert_eq!(self.rule, Self::RULE_UNICODE);
    Ok(UnicodeWhitespaceTokenizer::with_max_token_len_and_att(att, self.max_token_len)?.into())
  }
}
