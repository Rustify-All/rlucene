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
use super::uax29_url_email_tokenizer::UAX29URLEmailTokenizer;
use crate::core::analysis::{
  abstract_analysis_factory::AbstractAnalysisFactory,
  standard::standard_analyzer::DEFAULT_MAX_TOKEN_LENGTH, tokenizer_factory::TokenizerFactory,
};
use crate::core::util::{attribute_source::Attributes, error::lucene_error::Result};
use std::collections::HashMap;

/// Creates a [`UAX29URLEmailTokenizer`]. The optional `maxTokenLength` parameter defaults to 255
/// UTF-16 code units. For example, `maxTokenLength=120` lets a long word produce several tokens
/// of at most 120 units each.
#[derive(Debug)]
pub struct UAX29URLEmailTokenizerFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  max_token_length: i32,
}
impl UAX29URLEmailTokenizerFactory {
  /// Service name used in analysis configurations.
  pub const NAME: &'static str = "uax29UrlEmail";
  /// Parses `maxTokenLength` as a signed integer and rejects unknown parameters. The tokenizer
  /// checks the permitted range when the factory creates it.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let max_token_length =
      AbstractAnalysisFactory::get_int(args, "maxTokenLength", DEFAULT_MAX_TOKEN_LENGTH as i32)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      max_token_length,
    })
  }
  /// Returns an error. Use [`Self::new`] with an empty map for the defaults.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenizerFactory for UAX29URLEmailTokenizerFactory {
  type Stream = UAX29URLEmailTokenizer;
  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    let mut tokenizer = UAX29URLEmailTokenizer::with_att(att);
    // Convert negative lengths to zero so the tokenizer rejects them as nonpositive.
    tokenizer.set_max_token_length(self.max_token_length.max(0) as usize)?;
    Ok(tokenizer)
  }
}
