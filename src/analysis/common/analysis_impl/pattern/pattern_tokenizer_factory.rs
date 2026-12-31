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
use super::pattern_tokenizer::PatternTokenizer;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

#[derive(Debug)]
pub struct PatternTokenizerFactory {
  pub base: AbstractAnalysisFactory,
  pattern: Pattern,
  group: i32,
}

impl PatternTokenizerFactory {
  pub const NAME: &'static str = "pattern";
  pub const PATTERN: &'static str = "pattern";
  pub const GROUP: &'static str = "group";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let pattern = AbstractAnalysisFactory::get_pattern::<Self>(args, Self::PATTERN)?;
    let group = AbstractAnalysisFactory::get_int(args, Self::GROUP, -1)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      pattern,
      group,
    })
  }

  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenizerFactory for PatternTokenizerFactory {
  type Stream = PatternTokenizer;
  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    PatternTokenizer::with_att(att, self.pattern.clone(), self.group)
  }
}
