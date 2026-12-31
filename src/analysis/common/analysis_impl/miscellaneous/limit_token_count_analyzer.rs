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
use super::limit_token_count_filter::{LimitTokenCountFilter, check_limit};
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::analyzer_wrapper::AnalyzerWrapper;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::fmt;

/// Limits the number of tokens per field using the delegate's reuse strategy.
pub struct LimitTokenCountAnalyzer<A = AnalyzerEnum> {
  delegate: A,
  max_token_count: i32,
  consume_all_tokens: bool,
  stored_value: AnalyzerStoredValue,
}
impl<A: Analyzer> LimitTokenCountAnalyzer<A> {
  pub fn new(delegate: A, max_token_count: i32) -> Self {
    Self::with_consume_all_tokens(delegate, max_token_count, false)
  }
  pub fn with_consume_all_tokens(
    delegate: A,
    max_token_count: i32,
    consume_all_tokens: bool,
  ) -> Self {
    let stored_value = AnalyzerStoredValue::with_reuse_strategy(delegate.get_reuse_strategy());
    Self {
      delegate,
      max_token_count,
      consume_all_tokens,
      stored_value,
    }
  }
}
impl<A: Analyzer> AnalyzerWrapper for LimitTokenCountAnalyzer<A> {
  type Wrapped = A;
  fn get_wrapped_analyzer(&self, _field_name: &str) -> &A {
    &self.delegate
  }
  fn wrap_components(
    &self,
    _field_name: &str,
    components: TokenStreamComponents,
  ) -> Result<TokenStreamComponents> {
    check_limit(self.max_token_count)?;
    components.wrap(|input| {
      LimitTokenCountFilter::with_limit(input, self.max_token_count, self.consume_all_tokens)
    })
  }
}
impl<A: Analyzer> Analyzer for LimitTokenCountAnalyzer<A> {
  crate::impl_analyzer_wrapper!();
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
  fn fmt_analyzer(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Display::fmt(self, f)
  }
}
impl<A> Closeable for LimitTokenCountAnalyzer<A> {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
impl<A: Analyzer + 'static> From<LimitTokenCountAnalyzer<A>> for AnalyzerEnum {
  fn from(wrapper: LimitTokenCountAnalyzer<A>) -> Self {
    Self::Custom(Box::new(wrapper))
  }
}
impl<A: Analyzer> fmt::Display for LimitTokenCountAnalyzer<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("LimitTokenCountAnalyzer(")?;
    self.delegate.fmt_analyzer(f)?;
    write!(
      f,
      ", maxTokenCount={}, consumeAllTokens={})",
      self.max_token_count, self.consume_all_tokens
    )
  }
}
