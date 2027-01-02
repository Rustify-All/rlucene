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
use super::concatenate_graph_filter::{
  ConcatenateGraphFilter, DEFAULT_MAX_GRAPH_EXPANSIONS, DEFAULT_PRESERVE_POSITION_INCREMENTS,
  DEFAULT_TOKEN_SEPARATOR,
};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::collections::HashMap;

/// Creates a [`ConcatenateGraphFilter`]. Omit `tokenSeparator` for U+001F, provide an ASCII
/// character to join terms, or use an empty value for direct concatenation. With
/// `preservePositionIncrements=true` (the default), missing positions leave adjacent separators.
/// `maxGraphExpansions` bounds determinization work and path enumeration.
#[derive(Debug)]
pub struct ConcatenateGraphFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  token_separator: Option<char>,
  preserve_position_increments: bool,
  max_graph_expansions: i32,
}
impl ConcatenateGraphFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "concatenateGraph";
  /// Parses the separator, gap policy and expansion limit. The factory accepts a separator of one
  /// UTF-16 unit. The graph converter checks that it is ASCII.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let token_separator = Self::get_character(args, "tokenSeparator", DEFAULT_TOKEN_SEPARATOR)?;
    let preserve_position_increments = AbstractAnalysisFactory::get_boolean(
      args,
      "preservePositionIncrements",
      DEFAULT_PRESERVE_POSITION_INCREMENTS,
    );
    let max_graph_expansions =
      AbstractAnalysisFactory::get_int(args, "maxGraphExpansions", DEFAULT_MAX_GRAPH_EXPANSIONS)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      token_separator,
      preserve_position_increments,
      max_graph_expansions,
    })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for ConcatenateGraphFilterFactory {
  type Stream<T: TokenStream> = ConcatenateGraphFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    ConcatenateGraphFilter::with_options(
      input,
      self.token_separator,
      self.preserve_position_increments,
      self.max_graph_expansions,
    )
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
impl ConcatenateGraphFilterFactory {
  fn get_character(
    args: &mut HashMap<String, String>,
    name: &str,
    default_val: Option<char>,
  ) -> Result<Option<char>> {
    let Some(s) = args.remove(name) else {
      return Ok(default_val);
    };
    // An explicit empty separator disables separation. An omitted option keeps the default.
    if s.is_empty() {
      return Ok(None);
    }
    let mut chars = s.chars();
    if let Some(c) = chars.next()
      && c.len_utf16() == 1
      && chars.next().is_none()
    {
      return Ok(Some(c));
    }
    Err(LuceneError::illegal_argument(format!(
      "{name} should be a char. \"{s}\" is invalid"
    )))
  }
}
