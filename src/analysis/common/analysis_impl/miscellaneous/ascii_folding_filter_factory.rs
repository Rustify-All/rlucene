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
use super::ascii_folding_filter::ASCIIFoldingFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates an [`ASCIIFoldingFilter`]. With `preserveOriginal=true`, a changed term is followed by
/// its original spelling at the same position. The default emits only the folded term.
#[derive(Debug)]
pub struct ASCIIFoldingFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  preserve_original: bool,
}
impl ASCIIFoldingFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "asciiFolding";
  const PRESERVE_ORIGINAL: &'static str = "preserveOriginal";
  /// Reads the optional `preserveOriginal` flag and rejects unknown parameters.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let preserve_original =
      AbstractAnalysisFactory::get_boolean(args, Self::PRESERVE_ORIGINAL, false);
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      preserve_original,
    })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for ASCIIFoldingFilterFactory {
  type Stream<T: TokenStream> = ASCIIFoldingFilter<T>;
  type Normalized<T: TokenStream> = ASCIIFoldingFilter<T>;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    ASCIIFoldingFilter::with_preserve_original(input, self.preserve_original)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> Self::Normalized<T> {
    // An original spelling can help score exact matches during indexing. Single-term
    // normalization always returns just the folded form.
    ASCIIFoldingFilter::new(input)
  }
}
