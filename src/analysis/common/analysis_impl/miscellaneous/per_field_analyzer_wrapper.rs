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
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerReuseStrategy, AnalyzerStoredValue,
};
use crate::core::analysis::analyzer_wrapper::AnalyzerWrapper;
use crate::core::analysis::delegating_analyzer_wrapper::DelegatingAnalyzerWrapper;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashMap;
use std::fmt;

/// Selects an analyzer by field name for indexing and query parsing. For example, map `firstname`
/// and `lastname` to keyword analyzers and use a standard analyzer for all other fields. Use
/// [`AnalyzerEnum`] for different built-in analyzers, or share existing instances with `Arc<dyn
/// Analyzer>`. Stream reuse follows the selected analyzer.
pub struct PerFieldAnalyzerWrapper<A = AnalyzerEnum> {
  default_analyzer: A,
  field_analyzers: HashMap<String, A>,
  stored_value: AnalyzerStoredValue,
}

impl<A: Analyzer> PerFieldAnalyzerWrapper<A> {
  /// Uses the default analyzer for all fields.
  pub fn new(default_analyzer: A) -> Self {
    Self::with_field_analyzers(default_analyzer, HashMap::new())
  }

  /// Takes ownership of the field map. Unlisted fields use the default analyzer.
  pub fn with_field_analyzers(default_analyzer: A, field_analyzers: HashMap<String, A>) -> Self {
    Self {
      default_analyzer,
      field_analyzers,
      stored_value: AnalyzerStoredValue::per_field(),
    }
  }
}

impl<A: Analyzer> AnalyzerWrapper for PerFieldAnalyzerWrapper<A> {
  type Wrapped = A;

  fn get_wrapped_analyzer(&self, field_name: &str) -> &A {
    self
      .field_analyzers
      .get(field_name)
      .unwrap_or(&self.default_analyzer)
  }
}

impl<A: Analyzer> DelegatingAnalyzerWrapper for PerFieldAnalyzerWrapper<A> {}

impl<A: Analyzer> Analyzer for PerFieldAnalyzerWrapper<A> {
  crate::impl_analyzer_wrapper!();

  fn get_reuse_strategy(&self) -> &dyn AnalyzerReuseStrategy {
    self
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }

  fn fmt_analyzer(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Display::fmt(self, f)
  }
}

impl<A> Closeable for PerFieldAnalyzerWrapper<A> {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}

impl<A: Analyzer + 'static> From<PerFieldAnalyzerWrapper<A>> for AnalyzerEnum {
  fn from(wrapper: PerFieldAnalyzerWrapper<A>) -> Self {
    Self::Custom(Box::new(wrapper))
  }
}

impl<A: Analyzer> fmt::Display for PerFieldAnalyzerWrapper<A> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("PerFieldAnalyzerWrapper({")?;
    for (index, (field, analyzer)) in self.field_analyzers.iter().enumerate() {
      if index > 0 {
        f.write_str(", ")?;
      }
      write!(f, "{field}=")?;
      analyzer.fmt_analyzer(f)?;
    }
    f.write_str("}, default=")?;
    self.default_analyzer.fmt_analyzer(f)?;
    f.write_str(")")
  }
}
