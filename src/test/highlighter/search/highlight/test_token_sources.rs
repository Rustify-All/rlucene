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
use crate::analysis::token_attributes::payload_attribute_impl::PayloadAttributeImpl;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerEnum};
use crate::core::analysis::dummy::dummy_token_stream::DummyTokenStream;
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::document::document::Document;
use crate::core::document::field::Field;
use crate::core::document::field_type::FieldType;
use crate::core::document::fields::FieldTokenStreamEnum;
use crate::core::document::text_field::{TYPE_NOT_STORED, TextField};
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::term::Term;
use crate::core::index::term_vectors::TermVectors;
use crate::core::index::{BytesRef, directory_reader};
use crate::core::search::disjunction_max_query::DisjunctionMaxQuery;
use crate::core::util::attribute_source::{
  AttributeBinding, AttributeKey, AttributeSource, Attributes,
};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::highlighter::search::highlight::highlighter::Highlighter;
use crate::highlighter::search::highlight::highlighter_input::HighlighterInput;
use crate::highlighter::search::highlight::query_scorer::QueryScorer;
use crate::highlighter::search::highlight::simple_html_encoder::SimpleHTMLEncoder;
use crate::highlighter::search::highlight::simple_html_formatter::SimpleHTMLFormatter;
use crate::highlighter::search::highlight::token_sources::TokenSources;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents17;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::token::{self, Token};
use crate::test_framework::core::index::base_term_vectors_format_test_case::RandomTokenStream;
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_searcher, random, usually,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::RngExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

// LUCENE-2874
/// Tests [`TokenSources`] and, indirectly,
/// [`TokenStreamFromTermVector`](crate::highlighter::search::highlight::token_stream_from_term_vector::TokenStreamFromTermVector).
#[allow(dead_code)]
struct TestTokenSources;

const FIELD: &str = "text";

struct OverlappingTokenStream {
  tokens: Vec<Token>,
  i: i32,
  attributes: Attributes,
}

impl TokenStream for OverlappingTokenStream {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    self.i += 1;
    let Some(token) = self.tokens.get_mut(self.i as usize) else {
      return Ok(false);
    };
    self.attributes.clear_attributes()?;
    self
      .attributes
      .set_length(0)?
      .append_term_attribute(Some(token))?;
    self
      .attributes
      .set_offset(token.start_offset()?, token.end_offset()?)?;
    self
      .attributes
      .set_position_increment(token.get_position_increment()?)?;
    Ok(true)
  }

  fn reset(&mut self) -> Result<()> {
    self.i = -1;
    self.tokens = vec![
      token::with_range(Some("the"), 0, 3)?,
      token::with_range(Some("{fox}"), 0, 7)?,
      token::with_range(Some("fox"), 4, 7)?,
      token::with_range(Some("did"), 8, 11)?,
      token::with_range(Some("not"), 12, 15)?,
      token::with_range(Some("jump"), 16, 20)?,
    ];
    self.tokens[1].set_position_increment(0)
  }

  fn end(&mut self) -> Result<()> {
    self.default_end()
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    &self.attributes
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    &mut self.attributes
  }
}

impl Closeable for OverlappingTokenStream {}

#[test]
fn test_overlap_with_offset() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox did not jump";
  let directory = new_directory_shared(&mut random)?;
  // The writer requires an analyzer even when the field supplies its own stream.
  // Use the default analyzer in the five tests that supply their own streams.
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, AnalyzerEnum::default())?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vectors(true)?;
    // No positions!
    custom_type.set_store_term_vector_offsets(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(OverlappingTokenStream {
        tokens: Vec::new(),
        i: -1,
        attributes: default_attribute()?,
      }),
      custom_type,
    )?);
    index_writer.add_document(document)?;
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| index_writer.close()));
  IOUtils::finally_caught_result(write_result, close_result)?;
  let index_reader = Arc::new(directory_reader::open(directory.clone())?);
  assert_eq!(1, index_reader.num_docs()?);
  let index_searcher = new_searcher(&mut random, index_reader.clone())?;
  let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query = DisjunctionMaxQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD, "{fox}")).into(),
        SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
      ],
      1.0,
    )?;
    // let phrase_query = SpanNearQuery::new([
    //   SpanTermQuery::new(Term::from_text(FIELD, "{fox}")).into(),
    //   SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
    // ], 0, true)?;

    let hits = index_searcher.search(query.clone(), 1)?;
    assert_eq!(1, hits.total_hits.value());
    let mut highlighter = Highlighter::with_formatter_and_encoder(
      SimpleHTMLFormatter::new(),
      SimpleHTMLEncoder::new(),
      QueryScorer::new(query),
    );
    let mut token_stream = TokenSources::get_term_vector_token_stream_or_null(
      FIELD,
      index_reader.term_vectors()?.get(0)?.as_ref(),
      -1,
    )?
    .expect("term vector with offsets");
    assert_eq!(
      Some("<B>the fox</B> did not jump"),
      highlighter
        .get_best_fragment(HighlighterInput::from_term_vector(&mut token_stream), TEXT)?
        .as_deref()
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    index_reader.close()?;
    directory.close()
  }));
  IOUtils::finally_caught_result(read_result, close_result)
}

#[test]
fn test_overlap_with_positions_and_offset() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox did not jump";
  let directory = new_directory_shared(&mut random)?;
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, AnalyzerEnum::default())?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vectors(true)?;
    custom_type.set_store_term_vector_offsets(true)?;
    custom_type.set_store_term_vector_positions(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(OverlappingTokenStream {
        tokens: Vec::new(),
        i: -1,
        attributes: default_attribute()?,
      }),
      custom_type,
    )?);
    index_writer.add_document(document)?;
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| index_writer.close()));
  IOUtils::finally_caught_result(write_result, close_result)?;
  let index_reader = Arc::new(directory_reader::open(directory.clone())?);
  let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    assert_eq!(1, index_reader.num_docs()?);
    let index_searcher = new_searcher(&mut random, index_reader.clone())?;
    let query = DisjunctionMaxQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD, "{fox}")).into(),
        SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
      ],
      1.0,
    )?;
    // let phrase_query = SpanNearQuery::new([
    //   SpanTermQuery::new(Term::from_text(FIELD, "{fox}")).into(),
    //   SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
    // ], 0, true)?;

    let hits = index_searcher.search(query.clone(), 1)?;
    assert_eq!(1, hits.total_hits.value());
    let mut highlighter = Highlighter::with_formatter_and_encoder(
      SimpleHTMLFormatter::new(),
      SimpleHTMLEncoder::new(),
      QueryScorer::new(query),
    );
    let mut token_stream = TokenSources::get_term_vector_token_stream_or_null(
      FIELD,
      index_reader.term_vectors()?.get(0)?.as_ref(),
      -1,
    )?
    .expect("term vector with offsets");
    assert_eq!(
      Some("<B>the fox</B> did not jump"),
      highlighter
        .get_best_fragment(HighlighterInput::from_term_vector(&mut token_stream), TEXT)?
        .as_deref()
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    index_reader.close()?;
    directory.close()
  }));
  IOUtils::finally_caught_result(read_result, close_result)
}

#[test]
fn test_overlap_with_offset_exact_phrase() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox did not jump";
  let directory = new_directory_shared(&mut random)?;
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, AnalyzerEnum::default())?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vectors(true)?;
    // No positions!
    custom_type.set_store_term_vector_offsets(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(OverlappingTokenStream {
        tokens: Vec::new(),
        i: -1,
        attributes: default_attribute()?,
      }),
      custom_type,
    )?);
    index_writer.add_document(document)?;
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| index_writer.close()));
  IOUtils::finally_caught_result(write_result, close_result)?;
  let index_reader = Arc::new(directory_reader::open(directory.clone())?);
  let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    assert_eq!(1, index_reader.num_docs()?);
    let index_searcher = new_searcher(&mut random, index_reader.clone())?;
    // let query = DisjunctionMaxQuery::new([
    //   SpanTermQuery::new(Term::from_text(FIELD, "{fox}")).into(),
    //   SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
    // ], 1.0)?;
    let phrase_query = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD, "the")).into(),
        SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
      ],
      0,
      true,
    )?;

    let hits = index_searcher.search(phrase_query.clone(), 1)?;
    assert_eq!(1, hits.total_hits.value());
    let mut highlighter = Highlighter::with_formatter_and_encoder(
      SimpleHTMLFormatter::new(),
      SimpleHTMLEncoder::new(),
      QueryScorer::new(phrase_query),
    );
    let mut token_stream = TokenSources::get_term_vector_token_stream_or_null(
      FIELD,
      index_reader.term_vectors()?.get(0)?.as_ref(),
      -1,
    )?
    .expect("term vector with offsets");
    assert_eq!(
      Some("<B>the fox</B> did not jump"),
      highlighter
        .get_best_fragment(HighlighterInput::from_term_vector(&mut token_stream), TEXT)?
        .as_deref()
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    index_reader.close()?;
    directory.close()
  }));
  IOUtils::finally_caught_result(read_result, close_result)
}

#[test]
fn test_overlap_with_positions_and_offset_exact_phrase() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox did not jump";
  let directory = new_directory_shared(&mut random)?;
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, AnalyzerEnum::default())?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vectors(true)?;
    custom_type.set_store_term_vector_positions(true)?;
    custom_type.set_store_term_vector_offsets(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(OverlappingTokenStream {
        tokens: Vec::new(),
        i: -1,
        attributes: default_attribute()?,
      }),
      custom_type,
    )?);
    index_writer.add_document(document)?;
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| index_writer.close()));
  IOUtils::finally_caught_result(write_result, close_result)?;
  let index_reader = Arc::new(directory_reader::open(directory.clone())?);
  let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    assert_eq!(1, index_reader.num_docs()?);
    let index_searcher = new_searcher(&mut random, index_reader.clone())?;
    // let query = DisjunctionMaxQuery::new([
    //   SpanTermQuery::new(Term::from_text(FIELD, "the")).into(),
    //   SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
    // ], 1.0)?;
    let phrase_query = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD, "the")).into(),
        SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
      ],
      0,
      true,
    )?;

    let hits = index_searcher.search(phrase_query.clone(), 1)?;
    assert_eq!(1, hits.total_hits.value());
    let mut highlighter = Highlighter::with_formatter_and_encoder(
      SimpleHTMLFormatter::new(),
      SimpleHTMLEncoder::new(),
      QueryScorer::new(phrase_query),
    );
    let mut token_stream = TokenSources::get_term_vector_token_stream_or_null(
      FIELD,
      index_reader.term_vectors()?.get(0)?.as_ref(),
      -1,
    )?
    .expect("term vector with offsets");
    assert_eq!(
      Some("<B>the fox</B> did not jump"),
      highlighter
        .get_best_fragment(HighlighterInput::from_term_vector(&mut token_stream), TEXT)?
        .as_deref()
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    index_reader.close()?;
    directory.close()
  }));
  IOUtils::finally_caught_result(read_result, close_result)
}

#[test]
fn test_term_vector_without_offsets_doesnt_work() -> Result<()> {
  let mut random = random();
  let directory = new_directory_shared(&mut random)?;
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, AnalyzerEnum::default())?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vectors(true)?;
    custom_type.set_store_term_vector_offsets(false)?;
    custom_type.set_store_term_vector_positions(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(OverlappingTokenStream {
        tokens: Vec::new(),
        i: -1,
        attributes: default_attribute()?,
      }),
      custom_type,
    )?);
    index_writer.add_document(document)?;
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| index_writer.close()));
  IOUtils::finally_caught_result(write_result, close_result)?;

  let index_reader = directory_reader::open(directory.clone())?;
  let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    assert_eq!(1, index_reader.num_docs()?);
    let token_stream = TokenSources::get_term_vector_token_stream_or_null(
      FIELD,
      index_reader.term_vectors()?.get(0)?.as_ref(),
      -1,
    )?;
    assert!(token_stream.is_none());
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    index_reader.close()?;
    directory.close()
  }));
  IOUtils::finally_caught_result(read_result, close_result)
}

/// Use the text for both the token and its payload. Advance the offset by one.
fn get_token(cur_offset: &mut i32, text: &str) -> Result<Token> {
  let mut t = token::with_range(
    Some(text),
    *cur_offset,
    *cur_offset + text.encode_utf16().count() as i32,
  )?;
  t.set_payload(Some(BytesRef::from_string(text)))?;
  *cur_offset += 1;
  Ok(t)
}

// LUCENE-5294
#[test]
fn test_payloads() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let mut my_field_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
  my_field_type.set_store_term_vectors(true)?;
  my_field_type.set_store_term_vector_offsets(true)?;
  my_field_type.set_store_term_vector_positions(true)?;
  my_field_type.set_store_term_vector_payloads(true)?;

  let mut cur_offset = 0;
  let tokens = vec![
    get_token(&mut cur_offset, "foxes")?,
    get_token(&mut cur_offset, "can")?,
    get_token(&mut cur_offset, "jump")?,
    get_token(&mut cur_offset, "high")?,
  ];
  let mut doc = Document::new();
  doc.add(Field::from_token_stream(
    "field",
    FieldTokenStreamEnum::custom(CannedTokenStream::new(tokens.clone())),
    my_field_type,
  )?);
  writer.add_document(&mut random, doc)?;
  let reader = writer.get_reader(&mut random)?;
  writer.close(&mut random)?;
  assert_eq!(1, reader.num_docs()?);

  let mut ts = TokenSources::get_term_vector_token_stream_or_null(
    "field",
    reader.term_vectors()?.get(0)?.as_ref(),
    -1,
  )?
  .expect("term vector with offsets");
  // Check the existing attributes before adding Payload and resetting the stream.
  let attrs = ts.get_attribute_source_mut();
  assert!(attrs.has_attribute(AttributeKey::CharTerm));
  assert!(attrs.has_attribute(AttributeKey::PositionIncrement));
  assert!(attrs.has_attribute(AttributeKey::Offset));
  attrs.add_attribute_impl(PayloadAttributeImpl::new(), [AttributeBinding::payload()]);
  ts.reset()?;
  for token in tokens {
    assert!(ts.increment_token()?);
    let attrs = ts.get_attribute_source();
    assert_eq!(token.to_string(), attrs.to_string());
    assert_eq!(
      token.get_position_increment()?,
      attrs.get_position_increment()?
    );
    assert_eq!(token.get_payload()?, attrs.get_payload()?);
    assert_eq!(token.start_offset()?, attrs.start_offset()?);
    assert_eq!(token.end_offset()?, attrs.end_offset()?);
  }
  assert!(!ts.increment_token()?);
  reader.close()?;
  dir.close()
}

// Repeat ten times. The original test notes the optional seed 947083AB20AB2D4F.
#[test]
fn test_randomized_round_trip() -> Result<()> {
  let mut random = random();
  for _ in 0..10 {
    let distinct = TestUtil::next_int(&mut random, 1, 10);
    let mut terms = Vec::new();
    let mut term_bytes = Vec::new();
    for _ in 0..distinct {
      let term = TestUtil::random_realistic_unicode_string(&mut random);
      term_bytes.push(BytesRef::from_string(&term));
      terms.push(term);
    }
    let length = TestUtil::next_int(&mut random, 1, 10) as usize;
    let mut r_token_stream = RandomTokenStream::new(&mut random, length, &terms, &term_bytes)?;
    // Check for ambiguous stream order before comparing the round trip.
    let store_term_vector_positions = random.random_bool(0.5);
    let start_offsets = r_token_stream.get_start_offsets();
    let positions_increments = r_token_stream.get_positions_increments();
    // TODO Should RandomTokenStream ensure increasing end offsets for tokens
    // at the same position and start offset? That would allow more cases.
    if (1..positions_increments.len()).any(|i| {
      (!store_term_vector_positions || positions_increments[i] == 0)
        && start_offsets[i] == start_offsets[i - 1]
    }) {
      r_token_stream.close()?;
      continue;
    }
    // Sanity check the original stream.
    let mut original = r_token_stream.clone();
    let expected: Vec<_> = r_token_stream
      .get_terms()
      .iter()
      .map(String::as_str)
      .collect();
    assert_token_stream_contents17(
      &mut original,
      &expected,
      Some(start_offsets),
      Some(r_token_stream.get_end_offsets()),
      Some(positions_increments),
    )?;

    let dir = new_directory_shared(&mut random)?;
    let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
    let mut my_field_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    my_field_type.set_store_term_vectors(true)?;
    my_field_type.set_store_term_vector_offsets(true)?;
    my_field_type.set_store_term_vector_positions(store_term_vector_positions)?;
    // Storing payloads without positions would cause an error.
    let store_payloads = store_term_vector_positions && random.random_bool(0.5);
    my_field_type.set_store_term_vector_payloads(store_payloads)?;

    let mut doc = Document::new();
    doc.add(Field::from_token_stream(
      "field",
      FieldTokenStreamEnum::custom(original),
      my_field_type,
    )?);
    writer.add_document(&mut random, doc)?;
    let reader = writer.get_reader(&mut random)?;
    writer.close(&mut random)?;
    assert_eq!(1, reader.num_docs()?);
    let mut vector_token_stream = TokenSources::get_term_vector_token_stream_or_null(
      "field",
      reader.term_vectors()?.get(0)?.as_ref(),
      -1,
    )?
    .expect("term vector with offsets");
    // Sometimes check payloads.
    let check_payloads = store_payloads && usually(&mut random);
    if check_payloads {
      vector_token_stream
        .get_attribute_source_mut()
        .add_attribute_impl(PayloadAttributeImpl::new(), [AttributeBinding::payload()]);
    }
    assert_token_stream_contents17(
      &mut vector_token_stream,
      &expected,
      Some(start_offsets),
      Some(r_token_stream.get_end_offsets()),
      store_term_vector_positions.then_some(positions_increments),
    )?;
    // Test the payloads.
    if check_payloads {
      vector_token_stream.reset()?;
      let mut i = 0;
      while vector_token_stream.increment_token()? {
        assert_eq!(
          r_token_stream.get_payloads()[i].as_ref(),
          vector_token_stream.get_attribute_source().get_payload()?
        );
        i += 1;
      }
    }
    reader.close()?;
    dir.close()?;
    r_token_stream.close()?;
  }
  Ok(())
}

#[test]
fn test_max_start_offset_consistency() -> Result<()> {
  let mut random = random();
  let mut tv_field_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
  tv_field_type.set_store_term_vectors(true)?;
  tv_field_type.set_store_term_vector_offsets(true)?;
  tv_field_type.set_store_term_vector_positions(true)?;

  let dir = new_directory_shared(&mut random)?;
  let mut analyzer = MockAnalyzer::new(&mut random);
  // A start offset limit can stop consumption before the end of the stream.
  analyzer.set_enable_checks(false);
  let mut doc = Document::new();
  const TEXT: &str = " f gg h";
  // Fields own their streams. Transfer the two independent per-field streams
  // out of the analyzer's guards before handing the document to the writer.
  let foo = std::mem::replace(
    &mut *analyzer.token_stream_from_text("fooFld", TEXT.into())?,
    DummyTokenStream.into(),
  );
  doc.add(Field::from_token_stream(
    "fld_tv",
    FieldTokenStreamEnum::custom(foo),
    tv_field_type,
  )?);
  let bar = std::mem::replace(
    &mut *analyzer.token_stream_from_text("barFld", TEXT.into())?,
    DummyTokenStream.into(),
  );
  doc.add(TextField::from_token_stream(
    "fld_notv",
    FieldTokenStreamEnum::custom(bar),
  )?);

  let writer = RandomIndexWriter::new(&mut random, dir.clone())?;
  let write_result = catch_unwind(AssertUnwindSafe(|| {
    writer.add_document(&mut random, doc)?;
    writer.get_reader(&mut random)
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| writer.close(&mut random)));
  let reader = IOUtils::use_or_suppress_caught_result(write_result, close_result)?;
  let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let tv_fields = reader.term_vectors()?.get(0)?;
    for max_start_offset in -1..=TEXT.encode_utf16().count() as i32 {
      let mut tv_stream = TokenSources::get_token_stream(
        "fld_tv",
        tv_fields.as_ref(),
        TEXT,
        &analyzer,
        max_start_offset,
      )?;
      let mut ana_stream = TokenSources::get_token_stream(
        "fld_notv",
        tv_fields.as_ref(),
        TEXT,
        &analyzer,
        max_start_offset,
      )?;

      // Both streams must return the same tokens, all starting within the limit.
      tv_stream
        .get_attribute_source_mut()
        .ensure_packed_token_attributes(&[AttributeKey::Offset]);
      ana_stream
        .get_attribute_source_mut()
        .ensure_packed_token_attributes(&[AttributeKey::Offset]);
      tv_stream.reset()?;
      ana_stream.reset()?;
      while tv_stream.increment_token()? {
        assert!(ana_stream.increment_token()?);
        let start_offset = tv_stream.get_attribute_source().start_offset()?;
        assert_eq!(
          start_offset,
          ana_stream.get_attribute_source().start_offset()?
        );
        if max_start_offset >= 0 {
          assert!(start_offset <= max_start_offset);
        }
      }
      assert!(!ana_stream.increment_token()?);
      tv_stream.end()?;
      ana_stream.end()?;
      tv_stream.close()?;
      ana_stream.close()?;
    }
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| reader.close()));
  IOUtils::finally_caught_result(read_result, close_result)?;
  dir.close()
}
