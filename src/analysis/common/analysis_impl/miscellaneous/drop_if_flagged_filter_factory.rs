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
use super::drop_if_flagged_filter::DropIfFlaggedFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates a [`DropIfFlaggedFilter`]. An earlier filter can flag tokens for removal while
/// intermediate filters still have access to them. For example, `dropFlags=9` removes tokens with
/// both the first and fourth bits set.
#[derive(Debug)]
pub struct DropIfFlaggedFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  drop_flags: i32,
}

impl DropIfFlaggedFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "dropIfFlagged";

  /// Reads the integer `dropFlags` mask, defaulting to 2. Unrecognized entries remain in `args`.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let drop_flags = AbstractAnalysisFactory::get_int(args, "dropFlags", 2)?;
    Ok(Self { base, drop_flags })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl TokenFilterFactory for DropIfFlaggedFilterFactory {
  type Stream<T: TokenStream> = DropIfFlaggedFilter<T>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    DropIfFlaggedFilter::new(input, self.drop_flags)
  }

  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
