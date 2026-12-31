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
use super::elision_filter::ElisionFilter;
use crate::analysis::common::analysis_impl::fr::french_analyzer::DEFAULT_ARTICLES;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Loads articles once and shares them across analysis and normalization. For example, use
/// `articles=stopwordarticles.txt` and `ignoreCase=true` after standard tokenization and
/// lowercasing.
pub struct ElisionFilterFactory<A = ()> {
  pub base: AbstractAnalysisFactory,
  articles_file: Option<String>,
  ignore_case: bool,
  articles: A,
}

impl ElisionFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "elision";

  /// Reads optional article file names and the case setting (default false). Without a file,
  /// `inform` uses the default French articles.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let articles_file = args.remove("articles");
    let ignore_case = AbstractAnalysisFactory::get_boolean(args, "ignoreCase", false);
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      articles_file,
      ignore_case,
      articles: (),
    })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl ResourceLoaderAware for ElisionFilterFactory {
  type Loaded = ElisionFilterFactory<Arc<CharArraySet>>;
  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    let articles = if let Some(files) = &self.articles_file {
      Arc::new(
        AbstractAnalysisFactory::get_word_set(loader, files, self.ignore_case)?
          .ok_or_else(|| LuceneError::illegal_argument("No article files specified"))?,
      )
    } else {
      Arc::clone(&DEFAULT_ARTICLES)
    };
    Ok(ElisionFilterFactory {
      base: self.base,
      articles_file: self.articles_file,
      ignore_case: self.ignore_case,
      articles,
    })
  }
}

impl TokenFilterFactory for ElisionFilterFactory<Arc<CharArraySet>> {
  type Stream<T: TokenStream> = ElisionFilter<T>;
  type Normalized<T: TokenStream> = ElisionFilter<T>;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    ElisionFilter::new(input, Arc::clone(&self.articles))
  }
  fn normalize<T: TokenStream>(&self, input: T) -> Self::Normalized<T> {
    self.create(input)
  }
}
