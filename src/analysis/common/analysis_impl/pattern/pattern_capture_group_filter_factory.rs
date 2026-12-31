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
use super::pattern_capture_group_token_filter::PatternCaptureGroupTokenFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates a capture filter for a single `pattern`. For example, `([^a-z])` emits each character
/// outside the lowercase ASCII range at the position of its input term.
#[derive(Debug)]
pub struct PatternCaptureGroupFilterFactory {
  pub base: AbstractAnalysisFactory,
  pattern: Pattern,
  preserve_original: bool,
}

impl PatternCaptureGroupFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "patternCaptureGroup";

  /// Reads the required pattern. Set `preserve_original=false` to omit the original when captures
  /// are available.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let pattern = AbstractAnalysisFactory::get_pattern::<Self>(args, "pattern")?;
    // This factory reads preserve_original without consuming it or rejecting other keys.
    let preserve_original = args
      .get("preserve_original")
      .is_none_or(|s| s.eq_ignore_ascii_case("true"));
    Ok(Self {
      base,
      pattern,
      preserve_original,
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for PatternCaptureGroupFilterFactory {
  type Stream<T: TokenStream> = PatternCaptureGroupTokenFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    PatternCaptureGroupTokenFilter::new(input, self.preserve_original, [self.pattern.clone()])
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
