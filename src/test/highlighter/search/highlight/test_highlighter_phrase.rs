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
use crate::core::analysis::analyzer::AnalyzerEnum;
use crate::core::analysis::token_stream::{TokenStream, default_attribute};
use crate::core::document::document::Document;
use crate::core::document::field::{Field, Store};
use crate::core::document::field_type::FieldType;
use crate::core::document::fields::FieldTokenStreamEnum;
use crate::core::document::text_field::{TYPE_NOT_STORED, TYPE_STORED};
use crate::core::index::directory_reader;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::term::Term;
use crate::core::index::term_vectors::TermVectors;
use crate::core::search::phrase_query::{Builder, PhraseQuery};
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::bit_set::BitSet;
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
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_token_filter::ENGLISH_STOPSET;
use crate::test_framework::core::analysis::mock_tokenizer::WHITESPACE;
use crate::test_framework::core::analysis::token::{self, Token};
use crate::test_framework::core::search::fixed_bit_set_collector::FixedBitSetCollector;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_searcher, new_text_field, random,
};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestHighlighterPhrase;

const FIELD: &str = "text";

#[test]
fn test_concurrent_phrase() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox jumped";
  let directory = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, analyzer)?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vector_offsets(true)?;
    custom_type.set_store_term_vector_positions(true)?;
    custom_type.set_store_term_vectors(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(TokenStreamConcurrent::new()?),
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
    let phrase_query = PhraseQuery::from_terms_no_slop(FIELD, ["fox", "jumped"])?;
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
    )?;
    assert_eq!(
      highlighter.get_best_fragment(&mut TokenStreamConcurrent::new()?, TEXT)?,
      highlighter.get_best_fragment(
        HighlighterInput::from_term_vector(
          token_stream.as_mut().expect("term vector with offsets")
        ),
        TEXT
      )?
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
fn test_concurrent_span() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox jumped";
  let directory = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, analyzer)?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vector_offsets(true)?;
    custom_type.set_store_term_vector_positions(true)?;
    custom_type.set_store_term_vectors(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(TokenStreamConcurrent::new()?),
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
    let phrase_query = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD, "fox")).into(),
        SpanTermQuery::new(Term::from_text(FIELD, "jumped")).into(),
      ],
      0,
      true,
    )?;
    let bitset = index_searcher.search_with_collector_manager(
      phrase_query.clone(),
      &FixedBitSetCollector::create_manager(index_reader.max_doc()?),
    )?;
    assert_eq!(1, bitset.cardinality());
    let max_doc = index_reader.max_doc()?;
    let mut highlighter = Highlighter::with_formatter_and_encoder(
      SimpleHTMLFormatter::new(),
      SimpleHTMLEncoder::new(),
      QueryScorer::new(phrase_query),
    );
    let mut position = bitset.next_set_bit(0);
    while (position as i32) < max_doc - 1 {
      assert_eq!(0, position);
      let mut token_stream = TokenSources::get_term_vector_token_stream_or_null(
        FIELD,
        index_reader.term_vectors()?.get(position as i32)?.as_ref(),
        -1,
      )?;
      assert_eq!(
        highlighter.get_best_fragment(&mut TokenStreamConcurrent::new()?, TEXT)?,
        highlighter.get_best_fragment(
          HighlighterInput::from_term_vector(
            token_stream.as_mut().expect("term vector with offsets")
          ),
          TEXT
        )?
      );
      position = bitset.next_set_bit(position + 1);
    }
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    index_reader.close()?;
    directory.close()
  }));
  IOUtils::finally_caught_result(read_result, close_result)
}

#[test]
fn test_sparse_phrase() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox did not jump";
  let directory = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, analyzer)?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vector_offsets(true)?;
    custom_type.set_store_term_vector_positions(true)?;
    custom_type.set_store_term_vectors(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(TokenStreamSparse::new()?),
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
    let phrase_query = PhraseQuery::from_terms_no_slop(FIELD, ["did", "jump"])?;
    let hits = index_searcher.search(phrase_query.clone(), 1)?;
    assert_eq!(0, hits.total_hits.value());
    let mut highlighter = Highlighter::with_formatter_and_encoder(
      SimpleHTMLFormatter::new(),
      SimpleHTMLEncoder::new(),
      QueryScorer::new(phrase_query),
    );
    let mut token_stream = TokenSources::get_term_vector_token_stream_or_null(
      FIELD,
      index_reader.term_vectors()?.get(0)?.as_ref(),
      -1,
    )?;
    assert_eq!(
      highlighter.get_best_fragment(&mut TokenStreamSparse::new()?, TEXT)?,
      highlighter.get_best_fragment(
        HighlighterInput::from_term_vector(
          token_stream.as_mut().expect("term vector with offsets")
        ),
        TEXT
      )?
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
fn test_sparse_phrase_with_no_positions() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox did not jump";
  let directory = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, analyzer)?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_STORED)?;
    custom_type.set_store_term_vector_offsets(true)?;
    custom_type.set_store_term_vectors(true)?;
    document.add(Field::from_string(FIELD, TEXT, custom_type)?);
    index_writer.add_document(document)?;
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| index_writer.close()));
  IOUtils::finally_caught_result(write_result, close_result)?;
  let index_reader = Arc::new(directory_reader::open(directory.clone())?);
  let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    assert_eq!(1, index_reader.num_docs()?);
    let index_searcher = new_searcher(&mut random, index_reader.clone())?;
    let phrase_query = PhraseQuery::from_terms(1, FIELD, ["did", "jump"])?;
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
    )?;
    assert_eq!(
      Some("the fox <B>did</B> not <B>jump</B>"),
      highlighter
        .get_best_fragment(
          HighlighterInput::from_term_vector(
            token_stream.as_mut().expect("term vector with offsets")
          ),
          TEXT
        )?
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
fn test_sparse_span() -> Result<()> {
  let mut random = random();
  const TEXT: &str = "the fox did not jump";
  let directory = new_directory_shared(&mut random)?;
  let analyzer = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(&mut random, analyzer)?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    let mut custom_type = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    custom_type.set_store_term_vector_offsets(true)?;
    custom_type.set_store_term_vector_positions(true)?;
    custom_type.set_store_term_vectors(true)?;
    document.add(Field::from_token_stream(
      FIELD,
      FieldTokenStreamEnum::custom(TokenStreamSparse::new()?),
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
    let phrase_query = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD, "did")).into(),
        SpanTermQuery::new(Term::from_text(FIELD, "jump")).into(),
      ],
      0,
      true,
    )?;
    let hits = index_searcher.search(phrase_query.clone(), 1)?;
    assert_eq!(0, hits.total_hits.value());
    let mut highlighter = Highlighter::with_formatter_and_encoder(
      SimpleHTMLFormatter::new(),
      SimpleHTMLEncoder::new(),
      QueryScorer::new(phrase_query),
    );
    let mut token_stream = TokenSources::get_term_vector_token_stream_or_null(
      FIELD,
      index_reader.term_vectors()?.get(0)?.as_ref(),
      -1,
    )?;
    assert_eq!(
      highlighter.get_best_fragment(&mut TokenStreamSparse::new()?, TEXT)?,
      highlighter.get_best_fragment(
        HighlighterInput::from_term_vector(
          token_stream.as_mut().expect("term vector with offsets")
        ),
        TEXT
      )?
    );
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    index_reader.close()?;
    directory.close()
  }));
  IOUtils::finally_caught_result(read_result, close_result)
}

// Shows the need to sum the increments in WeightedSpanTermExtractor.
#[test]
fn test_stop_words() -> Result<()> {
  let mut random = random();
  let stop_analyzer = Arc::new(MockAnalyzer::with_filter(
    &mut random,
    WHITESPACE.clone(),
    true,
    ENGLISH_STOPSET.clone(),
  ));
  const TEXT: &str = "the ab the the cd the the the ef the";
  let directory = new_directory_shared(&mut random)?;
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(
      &mut random,
      AnalyzerEnum::Custom(Box::new(stop_analyzer.clone())),
    )?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    document.add(new_text_field(
      &mut random,
      FIELD,
      TEXT,
      Store::Yes,
      &mut HashMap::new(),
    )?);
    index_writer.add_document(document)?;
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| index_writer.close()));
  IOUtils::use_or_suppress_caught_result(write_result, close_result)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let index_reader = Arc::new(directory_reader::open(directory.clone())?);
    let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      assert_eq!(1, index_reader.num_docs()?);
      let index_searcher = new_searcher(&mut random, index_reader.clone())?;
      // Equivalent of "ab the the cd the the the ef"
      let mut builder = Builder::new();
      builder.add(Term::from_text(FIELD, "ab"), 0)?;
      builder.add(Term::from_text(FIELD, "cd"), 3)?;
      builder.add(Term::from_text(FIELD, "ef"), 7)?;
      let phrase_query = builder.build()?;

      let hits = index_searcher.search(phrase_query.clone(), 100)?;
      assert_eq!(1, hits.total_hits.value());
      let mut highlighter = Highlighter::with_formatter_and_encoder(
        SimpleHTMLFormatter::new(),
        SimpleHTMLEncoder::new(),
        QueryScorer::new(phrase_query),
      );
      assert_eq!(
        1,
        highlighter
          .get_best_fragments_with_analyzer(&stop_analyzer, FIELD, TEXT, 10)?
          .len()
      );
      Ok(())
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| index_reader.close()));
    IOUtils::use_or_suppress_caught_result(read_result, close_result)
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| directory.close()));
  IOUtils::finally_caught_result(result, close_result)
}

// WeightedSpanTermExtractor must require in_order when the original get_slop() is zero,
// even if accounting for position gaps makes the final slop positive.
#[test]
fn test_in_order_with_stop_words() -> Result<()> {
  let mut random = random();
  let stop_analyzer = Arc::new(MockAnalyzer::with_filter(
    &mut random,
    WHITESPACE.clone(),
    true,
    ENGLISH_STOPSET.clone(),
  ));
  const TEXT: &str = "the cd the ab the the the the the the the ab the cd the";
  let directory = new_directory_shared(&mut random)?;
  let index_writer = IndexWriter::new(
    directory.clone(),
    new_index_writer_config_with_analyzer(
      &mut random,
      AnalyzerEnum::Custom(Box::new(stop_analyzer.clone())),
    )?,
  )?;
  let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut document = Document::new();
    document.add(new_text_field(
      &mut random,
      FIELD,
      TEXT,
      Store::Yes,
      &mut HashMap::new(),
    )?);
    index_writer.add_document(document)?;
    Ok(())
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| index_writer.close()));
  IOUtils::use_or_suppress_caught_result(write_result, close_result)?;
  let result = catch_unwind(AssertUnwindSafe(|| {
    let index_reader = Arc::new(directory_reader::open(directory.clone())?);
    let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      assert_eq!(1, index_reader.num_docs()?);
      let index_searcher = new_searcher(&mut random, index_reader.clone())?;
      // Equivalent of "ab the cd"
      let mut builder = Builder::new();
      builder.add(Term::from_text(FIELD, "ab"), 0)?;
      builder.add(Term::from_text(FIELD, "cd"), 2)?;
      let phrase_query = builder.build()?;

      let hits = index_searcher.search(phrase_query.clone(), 100)?;
      assert_eq!(1, hits.total_hits.value());
      let mut highlighter = Highlighter::with_formatter_and_encoder(
        SimpleHTMLFormatter::new(),
        SimpleHTMLEncoder::new(),
        QueryScorer::new(phrase_query),
      );
      let frags = highlighter.get_best_fragments_with_analyzer(&stop_analyzer, FIELD, TEXT, 10)?;
      assert_eq!(1, frags.len());
      assert!(
        frags[0].contains("<B>ab</B> the <B>cd</B>"),
        "contains <B>ab</B> the <B>cd</B>"
      );
      assert!(
        !frags[0].contains("<B>cd</B> the <B>ab</B>"),
        "does not contain <B>cd</B> the <B>ab</B>"
      );
      Ok(())
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| index_reader.close()));
    IOUtils::use_or_suppress_caught_result(read_result, close_result)
  }));
  let close_result = catch_unwind(AssertUnwindSafe(|| directory.close()));
  IOUtils::finally_caught_result(result, close_result)
}

struct TokenStreamSparse {
  tokens: Vec<Token>,
  i: i32,
  attributes: Attributes,
}

impl TokenStreamSparse {
  fn new() -> Result<Self> {
    let mut stream = Self {
      tokens: Vec::new(),
      i: -1,
      attributes: default_attribute()?,
    };
    stream.reset()?;
    Ok(stream)
  }
}

impl TokenStream for TokenStreamSparse {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    self.i += 1;
    let Some(token) = self.tokens.get_mut(self.i as usize) else {
      return Ok(false);
    };
    self.attributes.clear_attributes()?;
    self
      .attributes
      .set_empty()?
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
      token::with_range(Some("fox"), 4, 7)?,
      token::with_range(Some("did"), 8, 11)?,
      token::with_range(Some("jump"), 16, 20)?,
    ];
    self.tokens[3].set_position_increment(2)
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

impl Closeable for TokenStreamSparse {}

struct TokenStreamConcurrent {
  tokens: Vec<Token>,
  i: i32,
  attributes: Attributes,
}

impl TokenStreamConcurrent {
  fn new() -> Result<Self> {
    let mut stream = Self {
      tokens: Vec::new(),
      i: -1,
      attributes: default_attribute()?,
    };
    stream.reset()?;
    Ok(stream)
  }
}

impl TokenStream for TokenStreamConcurrent {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    self.i += 1;
    let Some(token) = self.tokens.get_mut(self.i as usize) else {
      return Ok(false);
    };
    self.attributes.clear_attributes()?;
    self
      .attributes
      .set_empty()?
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
      token::with_range(Some("fox"), 4, 7)?,
      token::with_range(Some("jump"), 8, 14)?,
      token::with_range(Some("jumped"), 8, 14)?,
    ];
    self.tokens[3].set_position_increment(0)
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

impl Closeable for TokenStreamConcurrent {}
