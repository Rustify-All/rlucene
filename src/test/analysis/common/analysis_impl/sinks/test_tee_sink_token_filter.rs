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
use crate::analysis::common::analysis_impl::sinks::tee_sink_token_filter::TeeSinkTokenFilter;
use crate::core::analysis::{
  analyzer::{Analyzer, AnalyzerEnum},
  caching_token_filter::CachingTokenFilter,
  dummy::dummy_token_stream::DummyTokenStream,
  filtering_token_filter::{FilteringTokenFilter, delegate_filtering_token_filter},
  lower_case_filter::LowerCaseFilter,
  standard::standard_tokenizer::StandardTokenizer,
  token_filter::TokenFilter,
  token_stream::TokenStream,
};
use crate::core::document::{
  document::Document, field::Field, field_type::FieldType, fields::FieldTokenStreamEnum,
  text_field::TYPE_NOT_STORED,
};
use crate::core::index::{
  directory_reader,
  fields::Fields,
  index_reader::IndexReader,
  index_writer::IndexWriter,
  postings_enum::{ALL, PostingsEnum},
  term_vectors::TermVectors,
  terms::Terms,
  terms_enum::TermsEnum,
};
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::{
  base_token_stream_test_case::{TestTokenStreamAttributes, assert_token_stream_contents12},
  mock_analyzer::MockAnalyzer,
  mock_tokenizer::{MockTokenizer, WHITESPACE},
};
use crate::test_framework::core::util::{
  english::English,
  lucene_test_case::{new_directory_shared, new_index_writer_config_with_analyzer, random},
};
use std::sync::Arc;
use std::time::Instant;

struct TestTeeSinkTokenFilter {
  buffer1: String,
  buffer2: String,
  tokens1: &'static [&'static str],
  tokens2: &'static [&'static str],
}
impl TestTeeSinkTokenFilter {
  fn set_up() -> Self {
    let tokens1 = &[
      "The", "quick", "Burgundy", "Fox", "jumped", "over", "the", "lazy", "Red", "Dogs",
    ];
    let tokens2 = &[
      "The", "Lazy", "Dogs", "should", "stay", "on", "the", "porch",
    ];
    let mut buffer1 = String::new();
    for token in tokens1 {
      buffer1.push_str(token);
      buffer1.push(' ');
    }
    let mut buffer2 = String::new();
    for token in tokens2 {
      buffer2.push_str(token);
      buffer2.push(' ');
    }
    Self {
      buffer1,
      buffer2,
      tokens1,
      tokens2,
    }
  }
}

#[test]
fn test_end_offset_position_with_tee_sink_token_filter() -> Result<()> {
  let _case = TestTeeSinkTokenFilter::set_up();
  let mut rng = random();
  let dir = new_directory_shared(&mut rng)?;
  let analyzer = Arc::new(MockAnalyzer::with_automaton(
    &mut rng,
    WHITESPACE.clone(),
    false,
  ));
  let iwc = new_index_writer_config_with_analyzer(
    &mut rng,
    AnalyzerEnum::Custom(Box::new(analyzer.clone())),
  )?;
  let w = IndexWriter::new(dir.clone(), iwc)?;
  let mut doc = Document::new();
  // The indexed field owns the stream. This analyzer is not reused afterwards.
  let token_stream = std::mem::replace(
    &mut *analyzer.token_stream("field", "abcd   ".into())?,
    DummyTokenStream.into(),
  );
  let tee = TeeSinkTokenFilter::new(token_stream);
  let sink = tee.new_sink_token_stream()?;
  let mut ft = FieldType::from_ref(&*TYPE_NOT_STORED)?;
  ft.set_store_term_vectors(true)?;
  ft.set_store_term_vector_offsets(true)?;
  ft.set_store_term_vector_positions(true)?;
  let f1 = Field::from_token_stream("field", FieldTokenStreamEnum::custom(tee), ft.clone())?;
  let f2 = Field::from_token_stream("field", FieldTokenStreamEnum::custom(sink), ft)?;
  doc.add(f1);
  doc.add(f2);
  w.add_document(doc)?;
  w.close()?;
  drop(w);
  let r = directory_reader::open(dir.clone())?;
  let mut vectors = r.term_vectors()?;
  let fields = vectors.get(0)?.expect("term vectors");
  let vector = fields.terms("field")?.expect("field");
  assert_eq!(1, vector.size()?);
  let mut terms_enum = vector.iterator()?;
  terms_enum.next()?;
  assert_eq!(2, terms_enum.total_term_freq()?);
  let mut positions = terms_enum.postings_with_flags(None, ALL as i32)?;
  assert_ne!(positions.next_doc()?, NO_MORE_DOCS);
  assert_eq!(2, positions.freq()?);
  positions.next_position()?;
  assert_eq!(0, positions.start_offset()?);
  assert_eq!(4, positions.end_offset()?);
  positions.next_position()?;
  assert_eq!(8, positions.start_offset()?);
  assert_eq!(12, positions.end_offset()?);
  assert_eq!(NO_MORE_DOCS, positions.next_doc()?);
  r.close()?;
  dir.close()?;
  Arc::into_inner(analyzer)
    .expect("writer released analyzer")
    .close()
}
#[test]
fn test_general() -> Result<()> {
  let case = TestTeeSinkTokenFilter::set_up();
  let mut input = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  input.set_reader(case.buffer1.into())?;
  let mut source = TeeSinkTokenFilter::new(input);
  let mut sink = source.new_sink_token_stream()?;
  source
    .get_attribute_source_mut()
    .ensure_check_clear_attribute();
  sink
    .get_attribute_source_mut()
    .ensure_check_clear_attribute();
  assert_token_stream_contents12(&mut source, case.tokens1)?;
  assert_token_stream_contents12(&mut sink, case.tokens1)
}
#[test]
fn test_multiple_sources() -> Result<()> {
  let case = TestTeeSinkTokenFilter::set_up();
  let mut input = MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  input.set_reader(case.buffer1.into())?;
  let tee1 = TeeSinkTokenFilter::new(input);
  let mut source1 = CachingTokenFilter::new(tee1);
  source1
    .get_attribute_source_mut()
    .ensure_check_clear_attribute();
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(case.buffer2.into())?;
  let tee2 = TeeSinkTokenFilter::new(tokenizer);
  let mut source2 = tee2;
  assert_token_stream_contents12(&mut source1, case.tokens1)?;
  assert_token_stream_contents12(&mut source2, case.tokens2)?;
  let mut lower_casing = LowerCaseFilter::new(source1);
  let lower_case_tokens: Vec<String> = case.tokens1.iter().map(|t| t.to_lowercase()).collect();
  let expected: Vec<&str> = lower_case_tokens.iter().map(String::as_str).collect();
  assert_token_stream_contents12(&mut lower_casing, &expected)
}

fn standard_tokenizer(builder: &str) -> Result<StandardTokenizer> {
  let mut tokenizer = StandardTokenizer::new()?;
  tokenizer.set_reader(builder.into())?;
  tokenizer.reset()?;
  Ok(tokenizer)
}

// Manual comparison in the upstream test class, outside the JUnit test suite.
#[allow(dead_code)]
fn performance() -> Result<()> {
  let tok_count = [100, 500, 1000, 2000, 5000, 10000];
  let mod_counts = [1, 2, 5, 10, 20, 50, 100, 200, 500];
  for size in tok_count {
    let mut buffer = String::new();
    println!("-----Tokens: {size}-----");
    for i in 0..size {
      buffer.push_str(&English::int_to_english(i).to_uppercase());
      buffer.push(' ');
    }
    let mut tee_stream = TeeSinkTokenFilter::new(standard_tokenizer(&buffer)?);
    let mut sink = ModuloTokenFilter::new(tee_stream.new_sink_token_stream()?, 100);
    tee_stream.consume_all_tokens()?;
    sink.input.reset()?;
    let mut stream = ModuloTokenFilter::new(standard_tokenizer(&buffer)?, 100);
    let mut i = 0;
    while stream.increment_token()? {
      assert!(sink.increment_token()?);
      let a = stream.get_attribute_source();
      let b = sink.get_attribute_source();
      assert_eq!(
        &a.buffer()?[..a.length()?],
        &b.buffer()?[..b.length()?],
        "at token {i}"
      );
      i += 1;
    }
    for mod_count in mod_counts {
      let mut tf_pos = 0;
      let start = Instant::now();
      for _ in 0..20 {
        let mut stream = standard_tokenizer(&buffer)?;
        while stream.increment_token()? {
          tf_pos += stream.get_attribute_source().get_position_increment()?;
        }
        let mut stream = ModuloTokenFilter::new(standard_tokenizer(&buffer)?, mod_count);
        while stream.increment_token()? {
          tf_pos += stream.get_attribute_source().get_position_increment()?;
        }
      }
      println!(
        "ModCount: {mod_count} Two fields took {} ms",
        start.elapsed().as_millis()
      );
      let mut sink_pos = 0;
      let start = Instant::now();
      for _ in 0..20 {
        let mut tee_stream = TeeSinkTokenFilter::new(standard_tokenizer(&buffer)?);
        let mut sink = ModuloTokenFilter::new(tee_stream.new_sink_token_stream()?, mod_count);
        while tee_stream.increment_token()? {
          sink_pos += tee_stream.get_attribute_source().get_position_increment()?;
        }
        sink.input.reset()?;
        while sink.increment_token()? {
          sink_pos += sink.get_attribute_source().get_position_increment()?;
        }
      }
      println!(
        "ModCount: {mod_count} Tee fields took {} ms",
        start.elapsed().as_millis()
      );
      assert_eq!(sink_pos, tf_pos);
    }
    println!("- End Tokens: {size}-----");
  }
  Ok(())
}
struct ModuloTokenFilter<T> {
  input: T,
  mod_count: i32,
  count: i32,
}
impl<T> ModuloTokenFilter<T> {
  fn new(input: T, mod_count: i32) -> Self {
    Self {
      input,
      mod_count,
      count: 0,
    }
  }
}
impl<T: TokenStream> TokenStream for ModuloTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    let mut has_next = self.input.increment_token()?;
    while has_next && self.count % self.mod_count != 0 {
      self.count += 1;
      has_next = self.input.increment_token()?;
    }
    self.count += 1;
    Ok(has_next)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.input.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.input.get_attribute_source_mut()
  }
  fn reset(&mut self) -> Result<()> {
    self.input.reset()
  }
  fn end(&mut self) -> Result<()> {
    self.input.end()
  }
}
impl<T: TokenStream> Closeable for ModuloTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.input.close()
  }
}

#[allow(dead_code)]
struct ModuloSinkFilter<T: TokenStream> {
  base: FilteringTokenFilter<T>,
  count: i32,
  mod_count: i32,
}

// The upstream fixture is declared alongside ModuloTokenFilter but never instantiated.
#[allow(dead_code)]
impl<T: TokenStream> ModuloSinkFilter<T> {
  fn new(input: T, mod_count: i32) -> Self {
    Self {
      base: FilteringTokenFilter::new(input),
      count: 0,
      mod_count,
    }
  }

  fn accept(count: &mut i32, mod_count: i32) -> bool {
    let accepted = *count % mod_count == 0;
    *count += 1;
    accepted
  }
}

impl<T: TokenStream> TokenStream for ModuloSinkFilter<T> {
  type Attrs = T::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    self
      .base
      .increment_token(|_| Ok(Self::accept(&mut self.count, self.mod_count)))
  }

  delegate_filtering_token_filter!(base);
}

impl<T: TokenStream> TokenFilter for ModuloSinkFilter<T> {}

impl<T: TokenStream> Closeable for ModuloSinkFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
