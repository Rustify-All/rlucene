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
use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::caching_token_filter::CachingTokenFilter;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes, default_attribute};
use crate::core::document::document::Document;
use crate::core::document::fields::FieldTokenStreamEnum;
use crate::core::document::text_field::TextField;
use crate::core::index::BytesRef;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::multi_terms::get_term_postings_enum;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{new_directory_shared, random};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

const TOKENS: [&str; 4] = ["term1", "term2", "term3", "term2"];

#[test]
fn test_caching() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut doc = Document::new();
  let reset_count = Arc::new(AtomicI32::new(0));

  struct CountingTokenStream {
    index: usize,
    attributes: Attributes,
    reset_count: Arc<AtomicI32>,
  }

  impl Closeable for CountingTokenStream {}

  impl TokenStream for CountingTokenStream {
    type Attrs = Attributes;

    fn reset(&mut self) -> Result<()> {
      self.default_reset()?;
      self.reset_count.fetch_add(1, Ordering::SeqCst);
      Ok(())
    }

    fn increment_token(&mut self) -> Result<bool> {
      if self.index == TOKENS.len() {
        return Ok(false);
      }
      self.attributes.clear_attributes()?;
      self.attributes.append_str(Some(TOKENS[self.index]))?;
      self.index += 1;
      self.attributes.set_offset(0, 0)?;
      Ok(true)
    }

    fn end(&mut self) -> Result<()> {
      self.default_end()
    }

    fn get_attribute_source(&self) -> &Attributes {
      &self.attributes
    }

    fn get_attribute_source_mut(&mut self) -> &mut Attributes {
      &mut self.attributes
    }
  }

  let stream = CountingTokenStream {
    index: 0,
    attributes: default_attribute()?,
    reset_count: Arc::clone(&reset_count),
  };

  let mut stream = CachingTokenFilter::new(stream);

  // 1) We consume all tokens twice before we add the doc to the index.
  assert!(!stream.is_cached());
  stream.reset()?;
  assert!(!stream.is_cached());
  check_tokens(&mut stream)?;
  stream.reset()?;
  check_tokens(&mut stream)?;
  assert!(stream.is_cached());

  // The field takes ownership of the stream after the cache checks.
  doc.add(TextField::from_token_stream(
    "preanalyzed",
    FieldTokenStreamEnum::custom(stream),
  )?);

  // 2) Now add the document to the index and verify if all tokens are indexed.
  // Don't reset the stream here, the document writer should do that implicitly.
  writer.add_document(&mut random, &mut doc)?;

  let reader = writer.get_reader(&mut random)?;
  let mut term_positions =
    get_term_postings_enum(&reader, "preanalyzed", &BytesRef::from_string("term1"))?
      .expect("term1 should be indexed");
  assert_ne!(NO_MORE_DOCS, term_positions.next_doc()?);
  assert_eq!(1, term_positions.freq()?);
  assert_eq!(0, term_positions.next_position()?);

  term_positions = get_term_postings_enum(&reader, "preanalyzed", &BytesRef::from_string("term2"))?
    .expect("term2 should be indexed");
  assert_ne!(NO_MORE_DOCS, term_positions.next_doc()?);
  assert_eq!(2, term_positions.freq()?);
  assert_eq!(1, term_positions.next_position()?);
  assert_eq!(3, term_positions.next_position()?);

  term_positions = get_term_postings_enum(&reader, "preanalyzed", &BytesRef::from_string("term3"))?
    .expect("term3 should be indexed");
  assert_ne!(NO_MORE_DOCS, term_positions.next_doc()?);
  assert_eq!(1, term_positions.freq()?);
  assert_eq!(2, term_positions.next_position()?);
  reader.close()?;
  writer.close(&mut random)?;

  // 3) Reset the stream and consume tokens again.
  let analyzer = MockAnalyzer::new(&mut random);
  let mut reuse_token_stream = None;
  let mut stream = doc
    .get_field_mut("preanalyzed")
    .expect("preanalyzed field should exist")
    .token_stream(&analyzer, &mut reuse_token_stream)?
    .expect("preanalyzed field should retain its token stream");
  stream.reset()?;
  check_tokens(&mut stream)?;

  assert_eq!(1, reset_count.load(Ordering::SeqCst));

  dir.as_ref().close()
}

#[test]
fn test_double_reset_fails() -> Result<()> {
  let mut random = random();
  let analyzer = MockAnalyzer::new(&mut random);
  let input = analyzer.token_stream_from_text("field", "abc".into())?;
  let mut buffer = CachingTokenFilter::new(input);
  buffer.reset()?; // The first reset reaches the input.
  let error = buffer
    .reset() // The cache is still empty, so the input must reject the second reset.
    .expect_err("a second reset must reach the input and fail");
  let LuceneErrorKind::IllegalState(error) = error.kind() else {
    panic!("expected an illegal-state error, got {error:?}");
  };
  assert_eq!(
    "TokenStream contract violation: double reset()",
    error.message
  );
  Ok(())
}

fn check_tokens<S: TokenStream<Attrs = Attributes>>(stream: &mut S) -> Result<()> {
  let mut count = 0;
  while stream.increment_token()? {
    assert!(count < TOKENS.len());
    let (length, buffer) = stream.get_attribute_source().char_term_buffer()?;
    assert_eq!(TOKENS[count], buffer[..length].iter().collect::<String>());
    count += 1;
  }
  assert_eq!(TOKENS.len(), count);
  Ok(())
}
