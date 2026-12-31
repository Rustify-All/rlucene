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
use super::html_strip_char_filter::{EscapedTags, HTMLStripCharFilter};
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::char_filter_factory::CharFilterFactory;
use crate::core::analysis::reader::Reader;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;

/// Creates HTML filters for analysis. With `escapedTags` set to `a, title`, for example, the
/// filter preserves those tags before tokenization. Normalization passes the original reader
/// through unchanged.
pub struct HTMLStripCharFilterFactory {
  pub base: AbstractAnalysisFactory,
  escaped_tags: EscapedTags,
}

impl HTMLStripCharFilterFactory {
  /// The name used to identify this factory in analysis configurations.
  pub const NAME: &'static str = "htmlStrip";

  /// Parses the optional set of `escapedTags` and rejects unknown arguments.
  pub fn new(args: &mut HashMap<String, String>) -> Result<Self> {
    let base = AbstractAnalysisFactory::new(args)?;
    let tags = AbstractAnalysisFactory::get_set(args, "escapedTags");
    AbstractAnalysisFactory::reject_unknown(args)?;
    Ok(Self {
      base,
      escaped_tags: EscapedTags::new(tags.as_ref()),
    })
  }

  /// The no-argument entry point returns an error. Use `new` with an argument map.
  pub fn without_args() -> Result<Self> {
    Err(AbstractAnalysisFactory::default_ctor_exception())
  }
}

impl CharFilterFactory for HTMLStripCharFilterFactory {
  type Output<R: Reader> = HTMLStripCharFilter<R>;
  type Normalized<R: Reader> = R;

  fn create<R: Reader>(&self, input: R) -> Self::Output<R> {
    HTMLStripCharFilter::with_tags(input, self.escaped_tags.clone())
  }

  fn normalize<R: Reader>(&self, input: R) -> R {
    input
  }
}
