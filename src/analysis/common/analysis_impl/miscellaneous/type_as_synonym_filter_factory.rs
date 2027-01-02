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
use super::type_as_synonym_filter::TypeAsSynonymFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;
/// Creates a [`TypeAsSynonymFilter`]. The optional `prefix` is prepended to the type text. List
/// types in `ignore` to suppress their synonyms. The integer `synFlagsMask` selects which flag
/// bits to copy.
#[derive(Debug)]
pub struct TypeAsSynonymFilterFactory {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  prefix: Option<Arc<str>>,
  ignore: Option<Arc<HashSet<String>>>,
  syn_flags_mask: i32,
}
impl TypeAsSynonymFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "typeAsSynonym";

  /// Defaults to no prefix, no ignored types and all flag bits. Separate ignored types with
  /// commas or ASCII whitespace.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;

    let prefix = args.remove("prefix").map(Arc::from);
    let ignore = AbstractAnalysisFactory::get_set(args, "ignore").map(Arc::new);
    let syn_flags_mask = AbstractAnalysisFactory::get_int(args, "synFlagsMask", !0)?;
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      prefix,
      ignore,
      syn_flags_mask,
    })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for TypeAsSynonymFilterFactory {
  type Stream<T: TokenStream> = TypeAsSynonymFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    TypeAsSynonymFilter::with_options(
      input,
      self.prefix.clone(),
      self.ignore.clone(),
      self.syn_flags_mask,
    )
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
