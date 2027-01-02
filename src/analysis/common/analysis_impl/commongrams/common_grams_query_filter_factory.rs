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
use super::common_grams_filter_factory::CommonGramsFilterFactory;
use super::common_grams_query_filter::CommonGramsQueryFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::resource_loader::ResourceLoader;
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use std::collections::HashMap;
use std::sync::Arc;

/// Creates [`CommonGramsQueryFilter`] streams with a shared common word list.
pub struct CommonGramsQueryFilterFactory<W = ()> {
  pub base: CommonGramsFilterFactory<W>,
}
impl CommonGramsQueryFilterFactory {
  pub const NAME: &'static str = "commonGramsQuery";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    Ok(Self {
      base: CommonGramsFilterFactory::new(args)?,
    })
  }
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl<W> CommonGramsQueryFilterFactory<W> {
  pub fn is_ignore_case(&self) -> bool {
    self.base.is_ignore_case()
  }
}
impl CommonGramsQueryFilterFactory<Arc<CharArraySet>> {
  pub fn get_common_words(&self) -> &CharArraySet {
    self.base.get_common_words()
  }
}

impl ResourceLoaderAware for CommonGramsQueryFilterFactory {
  type Loaded = CommonGramsQueryFilterFactory<Arc<CharArraySet>>;
  fn inform<L: ResourceLoader + ?Sized>(self, loader: &L) -> Result<Self::Loaded> {
    Ok(CommonGramsQueryFilterFactory {
      base: self.base.inform(loader)?,
    })
  }
}
impl TokenFilterFactory for CommonGramsQueryFilterFactory<Arc<CharArraySet>> {
  type Stream<T: TokenStream> = CommonGramsQueryFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    let common_grams = self.base.create(input);
    CommonGramsQueryFilter::new(common_grams)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
