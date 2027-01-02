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
use super::cjk_width_char_filter::CJKWidthCharFilter;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::{char_filter_factory::CharFilterFactory, reader::Reader};
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

#[derive(Debug)]
pub struct CJKWidthCharFilterFactory {
  pub base: AbstractAnalysisFactory,
}

impl CJKWidthCharFilterFactory {
  pub const NAME: &'static str = "cjkWidth";
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;

    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self { base })
  }

  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl CharFilterFactory for CJKWidthCharFilterFactory {
  type Output<R: Reader> = CJKWidthCharFilter<R>;
  type Normalized<R: Reader> = CJKWidthCharFilter<R>;
  fn create<R: Reader>(&self, input: R) -> Self::Output<R> {
    CJKWidthCharFilter::new(input)
  }

  fn normalize<R: Reader>(&self, input: R) -> Self::Normalized<R> {
    self.create(input)
  }
}
