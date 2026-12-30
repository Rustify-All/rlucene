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
  Analyzer, AnalyzerReuseStrategy, AnalyzerStoredValue, TokenStreamComponents,
};
use crate::core::analysis::analyzer_wrapper::AnalyzerWrapper;
use crate::core::analysis::char_filter::CharFilter;
use crate::core::analysis::delegating_analyzer_wrapper::DelegatingAnalyzerWrapper;
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::index::BytesRef;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_bytes_analyzer::MockBytesAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestDelegatingAnalyzerWrapper;

#[test]
fn test_delegates_normalization() -> Result<()> {
  let mut random = random();
  let analyzer1 = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);
  let w1 = Wrapper::new(analyzer1);
  assert_eq!(BytesRef::from_string("Ab C"), w1.normalize("foo", "Ab C")?);
  let analyzer2 = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), true);
  let w2 = Wrapper::new(analyzer2);
  assert_eq!(BytesRef::from_string("ab c"), w2.normalize("foo", "Ab C")?);
  Ok(())
}

#[test]
fn test_delegates_attribute_factory() -> Result<()> {
  let analyzer1 = MockBytesAnalyzer::new();
  let w1 = Wrapper::new(analyzer1);
  let bytes: Vec<u8> = "Ab C".encode_utf16().flat_map(u16::to_le_bytes).collect();
  assert_eq!(BytesRef::from_bytes(bytes), w1.normalize("foo", "Ab C")?);
  Ok(())
}

#[test]
fn test_delegates_char_filter() -> Result<()> {
  let analyzer1 = CharFilterAnalyzer {
    stored_value: AnalyzerStoredValue::new(),
  };
  let w1 = Wrapper::new(analyzer1);
  assert_eq!(BytesRef::from_string("az c"), w1.normalize("foo", "ab c")?);
  Ok(())
}

// The anonymous delegating wrappers in this test all select a single analyzer.
struct Wrapper<A> {
  delegate: A,
  stored_value: AnalyzerStoredValue,
}

impl<A> Wrapper<A> {
  fn new(delegate: A) -> Self {
    Self {
      delegate,
      stored_value: AnalyzerStoredValue::global(),
    }
  }
}

impl<A: Analyzer> AnalyzerWrapper for Wrapper<A> {
  type Wrapped = A;

  fn get_wrapped_analyzer(&self, _field_name: &str) -> &A {
    &self.delegate
  }
}

impl<A: Analyzer> DelegatingAnalyzerWrapper for Wrapper<A> {}

impl<A: Analyzer> Analyzer for Wrapper<A> {
  crate::impl_analyzer_wrapper!();

  fn get_reuse_strategy(&self) -> &dyn AnalyzerReuseStrategy {
    self
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

impl<A> Closeable for Wrapper<A> {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}

struct CharFilterAnalyzer {
  stored_value: AnalyzerStoredValue,
}
impl Analyzer for CharFilterAnalyzer {
  fn init_reader_for_normalization(&self, _field: &str, reader: ReaderEnum) -> ReaderEnum {
    ReaderEnum::DummyCharFilter(DummyCharFilter::new(reader, 'b', 'z'))
  }
  fn create_components(&self, field: &str) -> Result<TokenStreamComponents> {
    let mut tokenizer = MockTokenizer::new(random());
    *tokenizer.get_attribute_source_mut() = self.attribute_factory(field);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(tokenizer)),
      None,
    ))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(CharFilterAnalyzer);

#[derive(Debug, Clone)]
pub struct DummyCharFilter {
  input: Box<ReaderEnum>,
  match_char: char,
  repl: char,
}
impl DummyCharFilter {
  fn new(input: ReaderEnum, match_char: char, repl: char) -> Self {
    Self {
      input: Box::new(input),
      match_char,
      repl,
    }
  }
}
impl CharFilter for DummyCharFilter {
  fn get_reader(&self) -> &ReaderEnum {
    &self.input
  }
  fn get_reader_mut(&mut self) -> &mut ReaderEnum {
    &mut self.input
  }
  fn correct(&self, current_off: i32) -> i32 {
    current_off
  }
}
impl Reader for DummyCharFilter {
  fn read_range(&mut self, buf: &mut [char], off: usize, len: usize) -> Result<i32> {
    let read = self.input.read_range(buf, off, len)?;
    for i in 0..read {
      let c = &mut buf[off + i as usize];
      if *c == self.match_char {
        *c = self.repl;
      }
    }
    Ok(read)
  }
  fn close(&mut self) -> Result<()> {
    CharFilter::close(self)
  }
}
