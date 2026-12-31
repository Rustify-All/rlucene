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
use super::min_hash_filter::{
  DEFAULT_BUCKET_COUNT, DEFAULT_HASH_COUNT, DEFAULT_HASH_SET_SIZE, MinHashConfig, MinHashFilter,
};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates [`MinHashFilter`] streams. Defaults are one hash variant, 512 buckets per variant and
/// one retained value per bucket. Normalization passes through unchanged.
#[derive(Debug)]
pub struct MinHashFilterFactory {
  pub base: AbstractAnalysisFactory,
  config: MinHashConfig,
}
impl MinHashFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "minHash";
  /// Parses `hashCount`, `bucketCount` and `hashSetSize` as positive counts. The optional
  /// `withRotation` defaults to true for multiple buckets and is effective only for single-value
  /// buckets.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let hash_count = AbstractAnalysisFactory::get_int(args, "hashCount", DEFAULT_HASH_COUNT)?;
    let bucket_count = AbstractAnalysisFactory::get_int(args, "bucketCount", DEFAULT_BUCKET_COUNT)?;
    let hash_set_size =
      AbstractAnalysisFactory::get_int(args, "hashSetSize", DEFAULT_HASH_SET_SIZE)?;
    let with_rotation =
      AbstractAnalysisFactory::get_boolean(args, "withRotation", bucket_count > 1);
    // Unconsumed parameters are left in the map. The filter factory creates streams infallibly.
    let config = MinHashConfig::new(hash_count, bucket_count, hash_set_size, with_rotation)?;
    Ok(Self { base, config })
  }
  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}
impl TokenFilterFactory for MinHashFilterFactory {
  type Stream<T: TokenStream> = MinHashFilter<T>;
  type Normalized<T: TokenStream> = T;
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T> {
    MinHashFilter::with_config(input, self.config)
  }
  fn normalize<T: TokenStream>(&self, input: T) -> T {
    input
  }
}
