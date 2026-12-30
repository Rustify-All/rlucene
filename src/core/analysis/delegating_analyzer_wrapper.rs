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
use super::analyzer::{
  Analyzer, AnalyzerReuseStrategy, ReuseStrategyFactory, TokenStreamComponents,
};
use super::analyzer_wrapper::AnalyzerWrapper;
use crate::core::util::error::lucene_error::Result;

/// A pure delegate shares each selected analyzer's reusable components.
/// Leave the four wrapping hooks unchanged and return `self` from
/// [`Analyzer::get_reuse_strategy`]. The wrapper's own storage supplies the
/// fallback strategy when a different analyzer adopts its reuse policy.
/// Both gap methods may be overridden in the concrete [`Analyzer`] implementation.
pub trait DelegatingAnalyzerWrapper: AnalyzerWrapper {}

// Borrow the wrapper for each cache operation so that moving it never leaves
// the reuse strategy pointing to its previous address.
struct DelegatingReuseStrategy<'a, W> {
  wrapper: &'a W,
}

impl<W: DelegatingAnalyzerWrapper> DelegatingReuseStrategy<'_, W> {
  fn get_reusable_components(&self, field_name: &str) -> Result<Option<TokenStreamComponents>> {
    let wrapped_analyzer = self.wrapper.get_wrapped_analyzer(field_name);
    wrapped_analyzer
      .get_reuse_strategy()
      .get_reusable_components(field_name)
  }

  fn set_reusable_components(
    &self,
    field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<()> {
    let wrapped_analyzer = self.wrapper.get_wrapped_analyzer(field_name);
    wrapped_analyzer
      .get_reuse_strategy()
      .set_reusable_components(field_name, components)
  }
}

impl<W: DelegatingAnalyzerWrapper> AnalyzerReuseStrategy for W {
  fn get_reusable_components(&self, field_name: &str) -> Result<Option<TokenStreamComponents>> {
    DelegatingReuseStrategy { wrapper: self }.get_reusable_components(field_name)
  }

  fn set_reusable_components(
    &self,
    field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<()> {
    DelegatingReuseStrategy { wrapper: self }.set_reusable_components(field_name, components)
  }

  fn fallback_strategy(&self) -> ReuseStrategyFactory {
    self.stored_value().fallback_strategy()
  }
}
