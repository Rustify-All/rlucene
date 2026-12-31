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
use super::type_token_filter::TypeTokenFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::filtering_token_filter::FilteringTokenFilter;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Filters token types after [`ResourceLoaderAware::inform`] loads the files listed in `types`.
/// For example, after a standard tokenizer, `types=stoptypes.txt` removes the listed types. Set
/// `useWhitelist=true` to keep only those types. Normalization leaves the stream unchanged.
pub struct TypeTokenFilterFactory<S = ()> {
  /// Original configuration and compatibility version.
  pub base: AbstractAnalysisFactory,
  use_whitelist: bool,
  stop_types_files: String,
  stop_types: S,
}

impl TypeTokenFilterFactory {
  /// Service name.
  pub const NAME: &'static str = "type";

  /// Consumes the required type resources and optional whitelist flag.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let stop_types_files = AbstractAnalysisFactory::require(args, "types")?;
    let use_whitelist = AbstractAnalysisFactory::get_boolean(args, "useWhitelist", false);
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      use_whitelist,
      stop_types_files,
      stop_types: (),
    })
  }

  /// The argument-free service loader constructor is unsupported.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl ResourceLoaderAware for TypeTokenFilterFactory {
  type Loaded = TypeTokenFilterFactory<Arc<HashSet<String>>>;
  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let files = AbstractAnalysisFactory::split_file_names(&self.stop_types_files);
    if files.is_empty() {
      return Err(LuceneError::illegal_argument("No type files specified"));
    }
    // Combine all resources into one set so duplicate type names have no effect.
    let mut stop_types = HashSet::new();
    for file in files {
      let types_lines =
        AbstractAnalysisFactory::get_lines(loader, file.trim_matches(|c| c <= ' '))?;
      stop_types.extend(types_lines);
    }
    Ok(TypeTokenFilterFactory {
      base: self.base,
      use_whitelist: self.use_whitelist,
      stop_types_files: self.stop_types_files,
      stop_types: Arc::new(stop_types),
    })
  }
}

impl TypeTokenFilterFactory<Arc<HashSet<String>>> {
  /// Types loaded from all configured resources.
  pub fn get_stop_types(&self) -> &HashSet<String> {
    &self.stop_types
  }
}

impl TokenFilterFactory for TypeTokenFilterFactory<Arc<HashSet<String>>> {
  type Stream<T: TokenStream> = FilteringTokenFilter<T, TypeTokenFilter>;
  type Normalized<T: TokenStream> = T;

  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    TypeTokenFilter::with_white_list(input, Arc::clone(&self.stop_types), self.use_whitelist)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
