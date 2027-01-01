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

/// Creates DropIfFlaggedFilter streams.
#[derive(Debug)]
pub struct DropIfFlaggedFilterFactory {
  pub base: AbstractAnalysisFactory,
  drop_flags: i32,
}

impl DropIfFlaggedFilterFactory {
  pub const NAME: &'static str = "dropIfFlagged";

  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let drop_flags = AbstractAnalysisFactory::get_int(args, "dropFlags", 2)?;
    Ok(Self { base, drop_flags })
  }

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
