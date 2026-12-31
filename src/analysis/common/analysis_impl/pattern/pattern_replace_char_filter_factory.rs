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
use super::pattern_replace_char_filter::PatternReplaceCharFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_filter_factory::CharFilterFactory;
use crate::core::analysis::pattern::Pattern;
use crate::core::analysis::reader::Reader;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
use std::sync::Arc;

/// Creates a character filter that replaces all matches before tokenization and during
/// normalization. With `pattern=([^a-z])` and an empty replacement, only lowercase ASCII letters
/// remain.
#[derive(Debug)]
pub struct PatternReplaceCharFilterFactory {
  pub base: AbstractAnalysisFactory,
  pattern: Pattern,
  replacement: Arc<str>,
}

impl PatternReplaceCharFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "patternReplace";

  /// Requires `pattern`. Omitting `replacement` deletes every match.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let pattern = AbstractAnalysisFactory::get_pattern::<Self>(args, "pattern")?;
    let replacement: Arc<str> = args.remove("replacement").unwrap_or_default().into();
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      pattern,
      replacement,
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl CharFilterFactory for PatternReplaceCharFilterFactory {
  type Output<R: Reader> = PatternReplaceCharFilter<R>;
  type Normalized<R: Reader> = PatternReplaceCharFilter<R>;
  fn create<R: Reader>(&self, input: R) -> Self::Output<R> {
    PatternReplaceCharFilter::new(self.pattern.clone(), Arc::clone(&self.replacement), input)
  }

  fn normalize<R: Reader>(&self, input: R) -> Self::Normalized<R> {
    self.create(input)
  }
}
