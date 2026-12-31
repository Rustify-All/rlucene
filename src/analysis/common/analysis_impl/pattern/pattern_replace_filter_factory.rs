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
use super::pattern_replace_filter::PatternReplaceFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
use std::sync::Arc;

/// Creates a per-term replacement filter. For example, `pattern=([^a-z])` with `replace=all` and
/// no replacement strips all characters outside the lowercase ASCII range from each term.
#[derive(Debug)]
pub struct PatternReplaceFilterFactory {
  pub base: AbstractAnalysisFactory,
  pattern: Pattern,
  replacement: Arc<str>,
  replace_all: bool,
}

impl PatternReplaceFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "patternReplace";

  /// Requires `pattern`. The `replacement` defaults to empty and `replace` accepts `first` or
  /// `all` (the default).
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let pattern = AbstractAnalysisFactory::get_pattern::<Self>(args, "pattern")?;
    let replacement: Arc<str> = args.remove("replacement").unwrap_or_default().into();
    let replace_all =
      AbstractAnalysisFactory::get(args, "replace", &["all", "first"], "all")? == "all";
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      pattern,
      replacement,
      replace_all,
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for PatternReplaceFilterFactory {
  type Stream<T: TokenStream> = PatternReplaceFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    PatternReplaceFilter::with_replacement(
      input,
      self.pattern.clone(),
      Arc::clone(&self.replacement),
      self.replace_all,
    )
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
