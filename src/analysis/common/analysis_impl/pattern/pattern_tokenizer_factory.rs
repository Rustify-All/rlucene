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

/// Creates a tokenizer from a required `pattern` and an optional `group`. For example, `\s+` with
/// the default group splits on runs of whitespace.
#[derive(Debug)]
pub struct PatternTokenizerFactory {
  pub base: AbstractAnalysisFactory,
  pattern: Pattern,
  group: i32,
}

impl PatternTokenizerFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "pattern";
  /// Argument naming the regular expression.
  pub const PATTERN: &'static str = "pattern";
  /// Argument selecting the group or split mode.
  pub const GROUP: &'static str = "group";
  /// Defaults to splitting (`-1`). Use 0 for whole matches or a positive number for a capturing
  /// group.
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

  /// The no-argument entry point returns an error. Use `new` with an argument map.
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
