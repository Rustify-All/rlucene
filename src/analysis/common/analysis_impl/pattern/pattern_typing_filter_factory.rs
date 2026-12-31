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
use super::pattern_typing_filter::{PatternTypingFilter, PatternTypingRule};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Loads rules in file order for a filter that sets token types and flags. A later filter can use
/// the type as a synonym or inspect the flags. Consider how these steps interact with multiword
/// synonyms.
///
/// Each rule has the form `flags pattern ::: replacement`. Start with a decimal integer followed
/// by one space and use 0 for no flags. Lines starting with `#` are comments. For example, `3
/// (\d+)\(?([a-z])\)? ::: legal2_$1_$2` sets the two lowest bits and assigns `legal2_401_k` to
/// both `401k` and `401(k)`.
#[derive(Debug)]
pub struct PatternTypingFilterFactory<R = ()> {
  pub base: AbstractAnalysisFactory,
  pattern_file: String,
  rules: R,
}

impl PatternTypingFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "patternTyping";

  /// Records the required `patternFile` resource. Call `inform` to load and compile its rules.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let pattern_file = AbstractAnalysisFactory::require(args, "patternFile")?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      pattern_file,
      rules: (),
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl ResourceLoaderAware for PatternTypingFilterFactory {
  type Loaded = PatternTypingFilterFactory<Arc<[PatternTypingRule]>>;
  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let mut rules = Vec::new();
    let lines = AbstractAnalysisFactory::get_lines(loader, &self.pattern_file)?;
    for line in lines {
      let (flags, line) = line
        .split_once(' ')
        .ok_or_else(|| LuceneError::illegal_argument("Missing space after pattern flags"))?;
      let flags = AbstractAnalysisFactory::parse_int(flags)?;
      // The spaces around the separator are significant. Keep the capture references in the
      // template for expansion against each term.
      let mut parts = line.split(" ::: ");
      let pattern = parts.next().unwrap_or_default();
      let template = parts.next().unwrap_or_default();
      if template.is_empty() || parts.any(|part| !part.is_empty()) {
        return Err(LuceneError::illegal_argument(
          "The PatternTypingFilter: Always two there are, no more, no less, a pattern and a replacement (separated by ' ::: ' )",
        ));
      }
      let compiled = Pattern::compile(pattern)?;
      rules.push(PatternTypingRule::new(compiled, flags, template));
    }
    Ok(PatternTypingFilterFactory {
      base: self.base,
      pattern_file: self.pattern_file,
      rules: rules.into(),
    })
  }
}

impl TokenFilterFactory for PatternTypingFilterFactory<Arc<[PatternTypingRule]>> {
  type Stream<T: TokenStream> = PatternTypingFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    PatternTypingFilter::new(input, Arc::clone(&self.rules))
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
