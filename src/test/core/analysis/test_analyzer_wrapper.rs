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
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::analyzer_wrapper::AnalyzerWrapper;
use crate::core::analysis::lower_case_filter::LowerCaseFilter;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[allow(dead_code)] // for quick search
struct TestAnalyzerWrapper;

#[test]
fn test_source_delegation() -> Result<()> {
  let source_called = Arc::new(AtomicBool::new(false));
  let analyzer = SourceAnalyzer {
    source_called: source_called.clone(),
    stored_value: AnalyzerStoredValue::new(),
  };
  let wrapped = LowerCaseWrapper {
    stored_value: AnalyzerStoredValue::with_reuse_strategy(analyzer.get_reuse_strategy()),
    analyzer,
  };
  let mut ts = wrapped.token_stream_from_text("", "text".into())?;
  assert!(source_called.load(Ordering::SeqCst));
  ts.close()
}

struct SourceAnalyzer {
  source_called: Arc<AtomicBool>,
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for SourceAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    let called = self.source_called.clone();
    Ok(TokenStreamComponents::with_source(
      move |_| {
        called.store(true, Ordering::SeqCst);
        Ok(())
      },
      AnalyzerTokenStreams::Custom(Box::new(CannedTokenStream::new(Vec::new()))),
    ))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(SourceAnalyzer);

struct LowerCaseWrapper {
  analyzer: SourceAnalyzer,
  stored_value: AnalyzerStoredValue,
}
impl AnalyzerWrapper for LowerCaseWrapper {
  type Wrapped = SourceAnalyzer;
  fn get_wrapped_analyzer(&self, _field: &str) -> &Self::Wrapped {
    &self.analyzer
  }
  fn wrap_components(
    &self,
    _field: &str,
    components: TokenStreamComponents,
  ) -> Result<TokenStreamComponents> {
    components.wrap(LowerCaseFilter::new)
  }
}

impl Analyzer for LowerCaseWrapper {
  crate::impl_analyzer_wrapper!();

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(LowerCaseWrapper);
