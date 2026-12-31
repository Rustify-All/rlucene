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
use super::simple_pattern_split_tokenizer::SimplePatternSplitTokenizer;
use super::simple_pattern_tokenizer::compile_dfa;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
use std::sync::Arc;

/// Compiles a Lucene `RegExp` that matches separators. For example, the Rust string literal `"[
/// \t\r\n]+"` matches runs of spaces, tabs and line breaks. The tokenizer takes the longest match
/// at a given start and never emits empty terms.
pub struct SimplePatternSplitTokenizerFactory {
  pub base: AbstractAnalysisFactory,
  dfa: Arc<CharacterRunAutomaton>,
}

impl SimplePatternSplitTokenizerFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "simplePatternSplit";
  /// Argument naming the Lucene regular expression.
  pub const PATTERN: &'static str = "pattern";
  /// Requires `pattern`. The optional `determinizeWorkLimit` bounds the effort spent
  /// determinizing the automaton and defaults to `Operations::DEFAULT_DETERMINIZE_WORK_LIMIT`.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let limit = AbstractAnalysisFactory::get_int(
      args,
      "determinizeWorkLimit",
      Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32,
    )?;
    let dfa = compile_dfa(
      &AbstractAnalysisFactory::require(args, Self::PATTERN)?,
      limit.max(0) as usize,
    )?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      dfa: Arc::new(CharacterRunAutomaton::new(dfa)?),
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenizerFactory for SimplePatternSplitTokenizerFactory {
  type Stream = SimplePatternSplitTokenizer;
  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    Ok(SimplePatternSplitTokenizer::with_dfa(
      att,
      Arc::clone(&self.dfa),
    ))
  }
}
