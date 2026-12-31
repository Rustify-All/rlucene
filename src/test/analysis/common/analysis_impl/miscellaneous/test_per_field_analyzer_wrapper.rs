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
use crate::analysis::common::analysis_impl::core::simple_analyzer::SimpleAnalyzer;
use crate::analysis::common::analysis_impl::core::whitespace_analyzer::WhitespaceAnalyzer;
use crate::analysis::common::analysis_impl::miscellaneous::ascii_folding_filter::ASCIIFoldingFilter;
use crate::analysis::common::analysis_impl::miscellaneous::per_field_analyzer_wrapper::PerFieldAnalyzerWrapper;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::analyzer_wrapper::AnalyzerWrapper;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_analyzes_to9;
use crate::test_framework::core::analysis::mock_char_filter::MockCharFilter;
use crate::test_framework::core::analysis::mock_tokenizer::MockTokenizer;
use crate::test_framework::core::util::lucene_test_case::random;
use parking_lot::{ArcMutexGuard, Mutex};
use std::collections::HashMap;
use std::sync::{Arc, Weak};

#[allow(dead_code)] // for quick search
struct TestPerFieldAnalyzerWrapper;

#[test]
fn test_per_field() -> Result<()> {
  let text = "Qwerty";
  let analyzer_per_field: HashMap<String, Arc<dyn Analyzer>> = HashMap::from([(
    "special".to_owned(),
    Arc::new(SimpleAnalyzer::new()) as Arc<dyn Analyzer>,
  )]);
  let default_analyzer = Arc::new(WhitespaceAnalyzer::new());
  let mut analyzer = PerFieldAnalyzerWrapper::with_field_analyzers(
    default_analyzer.clone() as Arc<dyn Analyzer>,
    analyzer_per_field,
  );
  {
    let mut token_stream = analyzer.token_stream_from_text("field", text.into())?;
    token_stream.reset()?;
    assert!(token_stream.increment_token()?);
    assert_eq!(
      "Qwerty",
      token_stream.get_attribute_source().to_string(),
      "WhitespaceAnalyzer does not lowercase"
    );
    assert!(!token_stream.increment_token()?);
    token_stream.end()?;
    token_stream.close()?;
  }
  {
    let mut token_stream = analyzer.token_stream_from_text("special", text.into())?;
    token_stream.reset()?;
    assert!(token_stream.increment_token()?);
    assert_eq!(
      "qwerty",
      token_stream.get_attribute_source().to_string(),
      "SimpleAnalyzer lowercases"
    );
    assert!(!token_stream.increment_token()?);
    token_stream.end()?;
    token_stream.close()?;
  }
  // Release the wrapper before taking back ownership of the default analyzer.
  analyzer.close()?;
  drop(analyzer);
  Arc::into_inner(default_analyzer)
    .expect("released default")
    .close()
}

#[test]
fn test_reuse_wrapped() -> Result<()> {
  let text = "Qwerty";
  let special_analyzer: Arc<dyn Analyzer> = Arc::new(SimpleAnalyzer::new());
  let default_analyzer: Arc<dyn Analyzer> = Arc::new(WhitespaceAnalyzer::new());
  let wrapper1 = Arc::new(PerFieldAnalyzerWrapper::with_field_analyzers(
    default_analyzer.clone(),
    HashMap::from([("special".to_owned(), special_analyzer.clone())]),
  ));

  // Release each exclusive borrow but retain the identity of its stream.
  let stream = |a: &dyn Analyzer, field: &str| -> Result<_> {
    Ok(ArcMutexGuard::into_arc(
      a.token_stream_from_text(field, text.into())?,
    ))
  };
  let ts1 = stream(&default_analyzer, "something")?;
  let ts2 = stream(&wrapper1, "something")?;
  let ts3 = stream(&wrapper1, "somethingElse")?;
  assert!(Arc::ptr_eq(&ts1, &ts2));
  assert!(Arc::ptr_eq(&ts2, &ts3));
  let ts1 = stream(&special_analyzer, "special")?;
  let ts2 = stream(&wrapper1, "special")?;
  assert!(Arc::ptr_eq(&ts1, &ts2));

  // An AnalyzerWrapper that adds a filter must use the fallback strategy.
  let mut wrapper2 = FoldingWrapper {
    stored_value: AnalyzerStoredValue::with_reuse_strategy(wrapper1.get_reuse_strategy()),
    wrapper: wrapper1.clone(),
    special_analyzer: special_analyzer.clone(),
    folded: Mutex::new(Weak::new()),
  };
  let ts3 = stream(&wrapper2, "special")?;
  assert!(!Arc::ptr_eq(&ts1, &ts3));
  assert!(wrapper2.folded.lock().ptr_eq(&Arc::downgrade(&ts3)));
  // The original cache must still contain the unfiltered stream.
  let ts2 = stream(&wrapper1, "special")?;
  assert!(Arc::ptr_eq(&ts1, &ts2));

  // Nested delegating wrappers must all return the same stream.
  let mut wrapper3 = PerFieldAnalyzerWrapper::with_field_analyzers(
    wrapper1.clone() as Arc<dyn Analyzer>,
    HashMap::from([("moreSpecial".to_owned(), special_analyzer.clone())]),
  );
  let ts1 = stream(&special_analyzer, "special")?;
  let ts2 = stream(&wrapper3, "special")?;
  assert!(Arc::ptr_eq(&ts1, &ts2));
  let ts3 = stream(&special_analyzer, "moreSpecial")?;
  let ts4 = stream(&wrapper3, "moreSpecial")?;
  assert!(Arc::ptr_eq(&ts3, &ts4));
  assert!(Arc::ptr_eq(&ts2, &ts3));
  wrapper3.close()?;
  wrapper2.close()?;
  drop(wrapper3);
  drop(wrapper2);
  Arc::into_inner(wrapper1).expect("released wrapper").close()
}

struct FoldingWrapper {
  wrapper: Arc<PerFieldAnalyzerWrapper<Arc<dyn Analyzer>>>,
  special_analyzer: Arc<dyn Analyzer>,
  stored_value: AnalyzerStoredValue,
  folded: Mutex<Weak<Mutex<AnalyzerTokenStreams>>>,
}

impl AnalyzerWrapper for FoldingWrapper {
  type Wrapped = PerFieldAnalyzerWrapper<Arc<dyn Analyzer>>;

  fn get_wrapped_analyzer(&self, _field_name: &str) -> &Self::Wrapped {
    &self.wrapper
  }

  fn wrap_components(
    &self,
    _field_name: &str,
    mut components: TokenStreamComponents,
  ) -> Result<TokenStreamComponents> {
    let special = self
      .special_analyzer
      .token_stream_from_text("special", "Qwerty".into())?;
    assert!(!Arc::ptr_eq(
      ArcMutexGuard::mutex(&special),
      ArcMutexGuard::mutex(&components.get_token_stream()?)
    ));
    let mut result = components.wrap(ASCIIFoldingFilter::new)?;
    *self.folded.lock() = Arc::downgrade(ArcMutexGuard::mutex(&result.get_token_stream()?));
    Ok(result)
  }
}

impl Analyzer for FoldingWrapper {
  crate::impl_analyzer_wrapper!();

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(FoldingWrapper);

#[test]
fn test_char_filters() -> Result<()> {
  let a = Arc::new(CharFilterAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  });
  let mut random = random();
  assert_analyzes_to9(&mut random, &a, "ab", &["aab"], Some(&[0]), Some(&[2]))?;
  // Wrapping the analyzer must preserve the character filter and its corrected offsets.
  let mut p = PerFieldAnalyzerWrapper::with_field_analyzers(a.clone(), HashMap::new());
  assert_analyzes_to9(&mut random, &p, "ab", &["aab"], Some(&[0]), Some(&[2]))?;
  p.close()?;
  // Release the wrapper’s reference before closing the shared delegate.
  drop(p);
  Arc::into_inner(a).expect("released analyzer").close()
}

struct CharFilterAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl Analyzer for CharFilterAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    Ok(TokenStreamComponents::new(
      Box::new(MockTokenizer::new(random()))
        as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
      None,
    ))
  }

  fn init_reader(&self, _field: &str, reader: ReaderEnum) -> ReaderEnum {
    ReaderEnum::MockCharFilter(MockCharFilter::new(reader, 7).expect("valid remainder"))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(CharFilterAnalyzer);
