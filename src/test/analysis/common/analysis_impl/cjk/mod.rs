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
mod test_cjk_analyzer;
mod test_cjk_bigram_filter;
mod test_cjk_bigram_filter_factory;
mod test_cjk_width_char_filter;
mod test_cjk_width_char_filter_factory;
mod test_cjk_width_filter;
mod test_cjk_width_filter_factory;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

// Each anonymous Analyzer supplies its own component and reader constructors.
struct CJKTestAnalyzer<F, I = fn(ReaderEnum) -> ReaderEnum> {
  stored: AnalyzerStoredValue,
  components: F,
  init: I,
}
impl<F: Fn() -> Result<TokenStreamComponents>> CJKTestAnalyzer<F> {
  fn new(components: F) -> Self {
    Self::with_reader(components, std::convert::identity)
  }
}
impl<F, I> CJKTestAnalyzer<F, I> {
  fn with_reader(components: F, init: I) -> Self {
    Self {
      stored: AnalyzerStoredValue::new(),
      components,
      init,
    }
  }
}
impl<
  F: Fn() -> Result<TokenStreamComponents> + Send + Sync,
  I: Fn(ReaderEnum) -> ReaderEnum + Send + Sync,
> Analyzer for CJKTestAnalyzer<F, I>
{
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    (self.components)()
  }
  fn init_reader(&self, _field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    (self.init)(reader)
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored
  }
}
impl<F, I> Closeable for CJKTestAnalyzer<F, I> {
  fn close(&mut self) -> Result<()> {
    self.stored.close()
  }
}
