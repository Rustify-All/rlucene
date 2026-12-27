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
use crate::analysis::common::analysis_impl::ngram::n_gram_tokenizer::NGramTokenizer;
use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerEnum, AnalyzerStoredValue, PerFieldReuseStrategy, ReuseStrategyEnum,
  TokenStreamComponents,
};
use crate::core::analysis::caching_token_filter::CachingTokenFilter;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::{
  TokenStream, TokenStreamAttributes, TokenStreamEnum2, default_attribute,
};
use crate::core::document::document::Document;
use crate::core::document::field::Field;
use crate::core::document::field_type::FieldType;
use crate::core::document::int_point::IntPoint;
use crate::core::document::stored_field::StoredField;
use crate::core::document::text_field::TYPE_STORED;
use crate::core::index::index_reader::{Identity, IndexReader};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::{IndexWriterConfig, OpenMode};
use crate::core::index::indexable_field::IndexableField;
use crate::core::index::stored_fields::StoredFields;
use crate::core::index::term::Term;
use crate::core::index::term_vectors::TermVectors;
use crate::core::index::two_phase_commit::TwoPhaseCommit;
use crate::core::index::{BytesRef, directory_reader};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::constant_score_query::ConstantScoreQuery;
use crate::core::search::double_values_source::constant;
use crate::core::search::field_exists_query::FieldExistsQuery;
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::index_or_doc_values_query::IndexOrDocValuesQuery;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_phrase_query::{
  Builder as MultiPhraseQueryBuilder, MultiPhraseQuery,
};
use crate::core::search::multi_term_query::{ConstantScoreBlendedRewrite, SCORING_BOOLEAN_REWRITE};
use crate::core::search::phrase_query::{Builder, PhraseQuery};
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::query::{IntoQuery, Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::regexp_query::RegexpQuery;
use crate::core::search::score_doc::ScoreDoc;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort::Sort;
use crate::core::search::sort_field::SortField;
use crate::core::search::synonym_query::Builder as SynonymQueryBuilder;
use crate::core::search::term_query::TermQuery;
use crate::core::search::term_range_query::TermRangeQuery;
use crate::core::search::top_docs::TopDocs;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::store::directory::DirEnum;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::attribute_source::{AttributeSource, Attributes};
use crate::core::util::automation::automata::Automata;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::automation::reg_exp::RegExp;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{CaughtResult, LuceneError, Result};
use crate::core::util::io_utils::IOUtils;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::highlighter::search::highlight::formatter::Formatter;
use crate::highlighter::search::highlight::fragmenter::Fragmenter;
use crate::highlighter::search::highlight::highlighter::Highlighter;
use crate::highlighter::search::highlight::highlighter_input::HighlighterInput;
use crate::highlighter::search::highlight::null_fragmenter::NullFragmenter;
use crate::highlighter::search::highlight::position_span::PositionSpan;
use crate::highlighter::search::highlight::query_scorer::QueryScorer;
use crate::highlighter::search::highlight::query_term_scorer::QueryTermScorer;
use crate::highlighter::search::highlight::scorer::Scorer;
use crate::highlighter::search::highlight::simple_fragmenter::SimpleFragmenter;
use crate::highlighter::search::highlight::simple_html_encoder::SimpleHTMLEncoder;
use crate::highlighter::search::highlight::simple_html_formatter::SimpleHTMLFormatter;
use crate::highlighter::search::highlight::simple_span_fragmenter::SimpleSpanFragmenter;
use crate::highlighter::search::highlight::text_fragment::TextFragment;
use crate::highlighter::search::highlight::token_group::TokenGroup;
use crate::highlighter::search::highlight::token_sources::{TokenSource, TokenSources};
use crate::highlighter::search::highlight::weighted_span_term::WeightedSpanTerm;
use crate::highlighter::search::highlight::weighted_span_term_extractor::{
  PositionCheckingMap, WeightedSpanTermExtractor, WeightedSpanTermExtractorBase,
  WeightedSpanTermExtractorDefaults,
};
use crate::highlighter::search::highlight::weighted_term::WeightedTerm;
use crate::queries::common_terms_query::CommonTermsQuery;
use crate::queries::function::function_score_query::FunctionScoreQuery;
use crate::queries::payloads::span_payload_check_query::SpanPayloadCheckQuery;
use crate::queries::span::span_multi_term_query_wrapper::SpanMultiTermQueryWrapper;
use crate::queries::span::span_near_query::SpanNearQuery;
use crate::queries::span::span_not_query::SpanNotQuery;
use crate::queries::span::span_or_query::SpanOrQuery;
use crate::queries::span::span_term_query::SpanTermQuery;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_payload_analyzer::MockPayloadAnalyzer;
use crate::test_framework::core::analysis::mock_token_filter::ENGLISH_STOPSET;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE, WHITESPACE};
use crate::test_framework::core::analysis::token::{self, Token};
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config_with_analyzer, new_log_merge_policy, new_searcher,
  random, random_from_seed,
};
use crate::test_framework::core::util::{DefaultCRReaderShared, DefaultIndexSearchCRShared};
use rand::{Rng, RngExt};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

/// JUnit Test for Highlighter class.
struct TestHighlighter {
  reader: DefaultCRReaderShared,
  dir1: Arc<DirEnum>,
  num_highlights: Cell<i32>,
  analyzer: Arc<MockAnalyzer>,
  dir2: Arc<DirEnum>,
  a: MockAnalyzer,
  field_type: FieldType,
}

const FIELD_NAME: &str = "contents";
const NUMERIC_FIELD_NAME: &str = "nfield";

const TEXTS: [&str; 9] = [
  "Hello this is a piece of text that is very long and contains too much preamble and the meat is really here which says kennedy has been shot",
  "This piece of text refers to Kennedy at the beginning then has a longer piece of text that is very long in the middle and finally ends with another reference to Kennedy",
  "JFK has been shot",
  "John Kennedy has been shot",
  "This text has a typo in referring to Keneddy",
  "wordx wordy wordz wordx wordy wordx worda wordb wordy wordc",
  "y z x y z a b",
  "lets is a the lets is a the lets is a the lets",
  "Attribute instances are reused for all tokens of a document. Thus, a TokenStream/-Filter needs to update the appropriate Attribute(s) in incrementToken(). The consumer, commonly the Lucene indexer, consumes the data in the Attributes and then calls incrementToken() again until it retuns false, which indicates that the end of the stream was reached. This means that in each call of incrementToken() a TokenStream/-Filter can safely overwrite the data in the Attribute instances. ",
];

impl TestHighlighter {
  // Convenience method for succinct tests; doesn't represent "best practice"
  fn get_any_token_stream(
    &self,
    searcher: &DefaultIndexSearchCRShared,
    field_name: &str,
    doc_id: i32,
  ) -> Result<
    TokenSource<<<DefaultCRReaderShared as IndexReader>::TermVectors as TermVectors>::Terms>,
  > {
    TokenSources::get_token_stream(
      field_name,
      searcher
        .get_index_reader()
        .term_vectors()?
        .get(doc_id)?
        .as_ref(),
      &searcher
        .stored_fields()?
        .document(doc_id)?
        .get(field_name)?
        .expect("stored text"),
      &self.analyzer,
      -1,
    )
  }
}

#[test]
fn test_function_score_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let term_query = TermQuery::new(Term::from_text(FIELD_NAME, "very"));
    let query = FunctionScoreQuery::new(term_query.into(), constant(1.0).into());

    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let hits = searcher.search_with_sort(
      query.clone(),
      10,
      Sort::with_fields([SortField::get_field_doc()?, SortField::get_field_score()?])?,
    )?;
    assert_eq!(2, hits.base.total_hits.value());
    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let highlighter = Highlighter::new(scorer);

    let doc_id0 = hits.base.score_docs[0].doc();
    let doc = searcher.stored_fields()?.document(doc_id0)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");

    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id0)?;
    let fragmenter = SimpleSpanFragmenter::new();
    let mut highlighter = highlighter.set_text_fragmenter(fragmenter);
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(
      Some(
        "Hello this is a piece of text that is <B>very</B> long and contains too much preamble and the meat is really here which says kennedy has been shot"
      ),
      fragment.as_deref(),
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_query_scorer_hits() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let phrase_query = PhraseQuery::from_terms_no_slop(FIELD_NAME, ["very", "long"])?;

    let query = phrase_query;
    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let hits = searcher.search(query.clone(), 10)?;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::new(scorer).set_text_fragmenter(SimpleSpanFragmenter::new());

    for score_doc in &hits.score_docs {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let stored_field = doc.get(FIELD_NAME)?.expect("stored text");

      let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      let fragmenter = SimpleSpanFragmenter::new();

      highlighter = highlighter.set_text_fragmenter(fragmenter);

      let fragment = highlighter.get_best_fragment(
        HighlighterInput::from_token_source(&mut stream),
        &stored_field,
      )?;

      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("{}", fragment.as_deref().unwrap_or("null"));
      }
    }
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_highlighting_common_terms_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut query = CommonTermsQuery::new(Occur::Must, Occur::Should, 3.0)?;
    query.add(Term::from_text(FIELD_NAME, "this")); // stop-word
    query.add(Term::from_text(FIELD_NAME, "long"));
    query.add(Term::from_text(FIELD_NAME, "very"));

    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let hits = searcher.search_with_sort(
      query.clone(),
      10,
      Sort::with_fields([SortField::get_field_doc()?, SortField::get_field_score()?])?,
    )?;
    assert_eq!(2, hits.base.total_hits.value());
    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let highlighter = Highlighter::new(scorer);

    let doc_id0 = hits.base.score_docs[0].doc();
    let doc = searcher.stored_fields()?.document(doc_id0)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");

    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id0)?;
    let fragmenter = SimpleSpanFragmenter::new();
    let mut highlighter = highlighter.set_text_fragmenter(fragmenter);
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(
      Some(
        "Hello this is a piece of text that is <B>very</B> <B>long</B> and contains too much preamble and the meat is really here which says kennedy has been shot"
      ),
      fragment.as_deref(),
    );
    drop(stream);

    let doc_id1 = hits.base.score_docs[1].doc();
    let doc = searcher.stored_fields()?.document(doc_id1)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");

    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id1)?;
    highlighter = highlighter.set_text_fragmenter(SimpleSpanFragmenter::new());
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(
      Some(
        "This piece of text refers to Kennedy at the beginning then has a longer piece of text that is <B>very</B>"
      ),
      fragment.as_deref(),
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_highlighting_synonym_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let mut builder = SynonymQueryBuilder::new(FIELD_NAME);
    builder.add_term(Term::from_text(FIELD_NAME, "jfk"))?;
    builder.add_term(Term::from_text(FIELD_NAME, "kennedy"))?;
    let query = builder.build();
    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let highlighter = Highlighter::new(scorer);
    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, 2)?;
    let fragmenter = SimpleSpanFragmenter::new();
    let mut highlighter = highlighter.set_text_fragmenter(fragmenter);
    let doc = searcher.stored_fields()?.document(2)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(Some("<B>JFK</B> has been shot"), fragment.as_deref());
    drop(stream);

    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, 3)?;
    let doc = searcher.stored_fields()?.document(3)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(
      Some("John <B>Kennedy</B> has been shot"),
      fragment.as_deref()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_highlighting_index_or_doc_values_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let mut boolean_query_builder = BooleanQueryBuilder::new();
    boolean_query_builder.add(
      TermQuery::new(Term::from_text(FIELD_NAME, "jfk")),
      Occur::Should,
    )?;
    boolean_query_builder.add(
      TermQuery::new(Term::from_text(FIELD_NAME, "kennedy")),
      Occur::Should,
    )?;
    let index_query = boolean_query_builder.build();
    let dv_query = TermRangeQuery::new_string_range(FIELD_NAME, Some("a"), Some("z"), true, true)?;

    let query = IndexOrDocValuesQuery::new(index_query, dv_query);
    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::new(scorer);
    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, 2)?;
    let doc = searcher.stored_fields()?.document(2)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(Some("<B>JFK</B> has been shot"), fragment.as_deref());
    drop(stream);

    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, 3)?;
    let doc = searcher.stored_fields()?.document(3)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(
      Some("John <B>Kennedy</B> has been shot"),
      fragment.as_deref()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

// The anonymous Query in testHighlightUnknownQueryAfterRewrite uses identity for equality and hashing.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HighlightUnknownQuery {
  id: Identity,
}

impl HighlightUnknownQuery {
  fn new() -> Self {
    Self {
      id: Identity::new(),
    }
  }
}

impl HasIdentity for HighlightUnknownQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for HighlightUnknownQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

impl QueryBase for HighlightUnknownQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = QueryWeight<IRC, SIM>;

  // Query.createWeight is unsupported until rewrite returns a primitive query.
  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    _boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Err(LuceneError::unsupported_operation(
      "Query null does not implement createWeight",
    ))
  }

  fn rewrite<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Query>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let mut query = CommonTermsQuery::new(Occur::Must, Occur::Should, 3.0)?;
    query.add(Term::from_text(FIELD_NAME, "this")); // stop-word
    query.add(Term::from_text(FIELD_NAME, "long"));
    query.add(Term::from_text(FIELD_NAME, "very"));
    Ok(Some(query.into()))
  }

  fn visit<QV: QueryVisitor>(&self, _visitor: &mut QV) -> Result<()> {
    Ok(())
  }

  fn to_string(&self, _field: &str) -> Result<String> {
    // The Java fixture returns null. QueryBase requires a String.
    Ok(String::new())
  }
}

#[test]
fn test_highlight_unknown_query_after_rewrite() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query = HighlightUnknownQuery::new();

    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let hits = searcher.search_with_sort(
      query.clone(),
      10,
      Sort::with_fields([SortField::get_field_doc()?, SortField::get_field_score()?])?,
    )?;
    assert_eq!(2, hits.base.total_hits.value());
    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let highlighter = Highlighter::new(scorer);

    let doc_id0 = hits.base.score_docs[0].doc();
    let doc = searcher.stored_fields()?.document(doc_id0)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");

    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id0)?;
    let fragmenter = SimpleSpanFragmenter::new();
    let mut highlighter = highlighter.set_text_fragmenter(fragmenter);
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(
      Some(
        "Hello this is a piece of text that is <B>very</B> <B>long</B> and contains too much preamble and the meat is really here which says kennedy has been shot"
      ),
      fragment.as_deref(),
    );
    drop(stream);

    let doc_id1 = hits.base.score_docs[1].doc();
    let doc = searcher.stored_fields()?.document(doc_id1)?;
    let stored_field = doc.get(FIELD_NAME)?.expect("stored text");

    let mut stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id1)?;
    highlighter = highlighter.set_text_fragmenter(SimpleSpanFragmenter::new());
    let fragment = highlighter.get_best_fragment(
      HighlighterInput::from_token_source(&mut stream),
      &stored_field,
    )?;
    assert_eq!(
      Some(
        "This piece of text refers to Kennedy at the beginning then has a longer piece of text that is <B>very</B>"
      ),
      fragment.as_deref(),
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_highlighting_with_default_field() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let s1 = "I call our world Flatland, not because we call it so,";

    // Verify that a query against the default field results in text being
    // highlighted
    // regardless of the field name.

    let q = PhraseQuery::from_terms(3, FIELD_NAME, ["world", "flatland"])?;

    let expected = "I call our <B>world</B> <B>Flatland</B>, not because we call it so,";
    let observed = test.highlight_field(q.into(), "SOME_FIELD_NAME", s1)?;
    if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
      println!("Expected: \"{expected}\nObserved: \"{observed}");
    }
    assert_eq!(
      expected, observed,
      "Query in the default field results in text for *ANY* field being highlighted"
    );

    // Verify that a query against a named field does not result in any
    // highlighting
    // when the query field name differs from the name of the field being
    // highlighted,
    // which in this example happens to be the default field name.
    let q = PhraseQuery::from_terms(3, "text", ["world", "flatland"])?;

    let expected = s1;
    let observed = test.highlight_field(q.clone().into(), FIELD_NAME, s1)?;
    if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
      println!("Expected: \"{expected}\nObserved: \"{observed}");
    }
    assert_eq!(
      s1,
      test.highlight_field(q.into(), FIELD_NAME, s1)?,
      "Query in a named field does not result in highlighting when that field isn't in the query"
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

impl TestHighlighter {
  /// This method intended for use with `test_highlighting_with_default_field()`
  fn highlight_field(&self, query: Query, field_name: &str, text: &str) -> Result<String> {
    let mut token_stream = self
      .analyzer
      .token_stream_from_text(field_name, text.into())?;
    // Assuming "<B>", "</B>" used to highlight
    let formatter = SimpleHTMLFormatter::new();
    let scorer = QueryScorer::with_default_field(query, Some(field_name), Some(FIELD_NAME));
    let highlighter = Highlighter::with_formatter(formatter, scorer);
    let mut highlighter =
      highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(i32::MAX));

    let rv = highlighter.get_best_fragments_with_separator(
      &mut token_stream,
      text,
      1,
      "(FIELD TEXT TRUNCATED)",
    )?;
    Ok(if rv.is_empty() { text.to_string() } else { rv })
  }
}

#[test]
fn test_simple_span_highlighter() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let (searcher, query, hits) = test.do_searching(
      &mut random,
      TermQuery::new(Term::from_text(FIELD_NAME, "kennedy")),
    )?;

    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::new(scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc = searcher.stored_fields()?.document(score_doc.doc)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test
        .analyzer
        .token_stream_from_text(FIELD_NAME, text.as_ref().into())?;
      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        &mut token_stream,
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    // Not sure we can assert anything here - just running to check we dont
    // throw any exceptions
    Ok(())
  }));
  test.tear_down_after(result)
}

// LUCENE-2229
#[test]
fn test_simple_span_highlighter_with_stop_words_straddling_fragment_boundaries() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let (searcher, query, hits) = test.do_searching(
      &mut random,
      PhraseQuery::from_terms_no_slop(FIELD_NAME, ["all", "tokens"])?,
    )?;

    let max_num_fragments_required = 1;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    // Fix the fragmenter type for the loop. Each hit gets a fresh instance below.
    let mut highlighter = Highlighter::new(scorer).set_text_fragmenter(SimpleSpanFragmenter::new());

    assert_eq!(1, hits.total_hits.value(), "Must have one hit");
    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc = searcher.stored_fields()?.document(score_doc.doc)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test
        .analyzer
        .token_stream_from_text(FIELD_NAME, text.as_ref().into())?;

      highlighter = highlighter.set_text_fragmenter(SimpleSpanFragmenter::with_fragment_size(36));

      let result = highlighter.get_best_fragments_with_separator(
        &mut token_stream,
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }

      assert!(
        result.encode_utf16().count() < 60,
        "Fragment must be less than 60 characters long"
      );
    }
    Ok(())
  }));
  test.tear_down_after(result)
}

// LUCENE-1752
#[test]
fn test_repeating_terms_in_mult_booleans() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let content = "x y z a b c d e f g b c g";
    let f1 = "f1";
    let f2 = "f2";

    let f1ph1 = PhraseQuery::from_terms_no_slop(f1, ["a", "b", "c", "d"])?;

    let f2ph1 = PhraseQuery::from_terms_no_slop(f2, ["a", "b", "c", "d"])?;

    let f1ph2 = PhraseQuery::from_terms_no_slop(f1, ["b", "c", "g"])?;

    let f2ph2 = PhraseQuery::from_terms_no_slop(f2, ["b", "c", "g"])?;

    let mut boolean_query = BooleanQueryBuilder::new();
    let mut left_child = BooleanQueryBuilder::new();
    left_child.add(f1ph1, Occur::Should)?;
    left_child.add(f2ph1, Occur::Should)?;
    boolean_query.add(left_child.build(), Occur::Must)?;

    let mut right_child = BooleanQueryBuilder::new();
    right_child.add(f1ph2, Occur::Should)?;
    right_child.add(f2ph2, Occur::Should)?;
    boolean_query.add(right_child.build(), Occur::Must)?;

    let mut scorer = QueryScorer::with_field(boolean_query.build(), Some(f1));
    scorer.set_expand_multi_term_query(false);

    let mut h = Highlighter::with_formatter(&test, scorer);

    let analyzer = MockAnalyzer::with_automaton(&mut random, WHITESPACE.clone(), false);

    h.get_best_fragment_with_analyzer(&analyzer, f1, content)?;

    assert!(
      test.num_highlights.get() == 7,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_simple_query_scorer_phrase_highlighting() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut builder = Builder::new();
    builder.add(Term::from_text(FIELD_NAME, "very"), 0)?;
    builder.add(Term::from_text(FIELD_NAME, "long"), 1)?;
    builder.add(Term::from_text(FIELD_NAME, "contains"), 3)?;
    let phrase_query = builder.build()?;
    let (searcher, query, hits) = test.do_searching(&mut random, phrase_query)?;

    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::with_formatter(&test, scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    assert!(
      test.num_highlights.get() == 3,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );

    test.num_highlights.set(0);

    let mut builder = Builder::new();
    builder.add(Term::from_text(FIELD_NAME, "piece"), 1)?;
    builder.add(Term::from_text(FIELD_NAME, "text"), 3)?;
    builder.add(Term::from_text(FIELD_NAME, "refers"), 4)?;
    builder.add(Term::from_text(FIELD_NAME, "kennedy"), 6)?;
    let phrase_query = builder.build()?;

    let (searcher, query, hits) = test.do_searching(&mut random, phrase_query)?;

    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::with_formatter(&test, scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    assert!(
      test.num_highlights.get() == 4,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );

    test.num_highlights.set(0);

    let mut builder = Builder::new();
    builder.add(Term::from_text(FIELD_NAME, "lets"), 0)?;
    builder.add(Term::from_text(FIELD_NAME, "lets"), 4)?;
    builder.add(Term::from_text(FIELD_NAME, "lets"), 8)?;
    builder.add(Term::from_text(FIELD_NAME, "lets"), 12)?;
    let phrase_query = builder.build()?;

    let (searcher, query, hits) = test.do_searching(&mut random, phrase_query)?;

    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::with_formatter(&test, scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    assert!(
      test.num_highlights.get() == 4,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_span_regex_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query =
      SpanOrQuery::new([
        SpanMultiTermQueryWrapper::new(RegexpQuery::new(Term::from_text(FIELD_NAME, "ken.*"))?)
          .into(),
      ])?;
    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let hits = searcher.search(query.clone(), 100)?;
    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::with_formatter(&test, scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    assert!(
      test.num_highlights.get() == 5,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_regex_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query = RegexpQuery::new(Term::from_text(FIELD_NAME, "ken.*"))?;
    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let hits = searcher.search(query.clone(), 100)?;
    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::with_formatter(&test, scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    assert!(
      test.num_highlights.get() == 5,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_external_reader() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query = RegexpQuery::new(Term::from_text(FIELD_NAME, "ken.*"))?;
    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let hits = searcher.search(query.clone(), 100)?;
    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_reader(query, test.reader.clone(), Some(FIELD_NAME));
    let mut highlighter = Highlighter::with_formatter(&test, scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    assert!(
      test
        .reader
        .doc_freq(&Term::from_text(FIELD_NAME, "hello"))?
        > 0
    );
    assert!(
      test.num_highlights.get() == 5,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_dimensional_range_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    // doesn't currently highlight, but make sure it doesn't cause exception either
    let query = IntPoint::new_range_query(NUMERIC_FIELD_NAME, 2, 6)?;
    let searcher = new_searcher(&mut random, test.reader.clone())?;
    let hits = searcher.search(query.clone(), 100)?;
    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::with_formatter(&test, scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let text = searcher
        .stored_fields()?
        .document(score_doc.doc)?
        .get_field(NUMERIC_FIELD_NAME)
        .expect("stored numeric field")
        .numeric_value()?
        .expect("numeric value")
        .to_string();
      let mut token_stream = test
        .analyzer
        .token_stream_from_text(FIELD_NAME, (&text).into())?;

      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      //      String result =
      highlighter.get_best_fragments_with_separator(
        &mut token_stream,
        &text,
        max_num_fragments_required,
        "...",
      )?;
      // if (VERBOSE) System.out.println("\t" + result);
    }
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_simple_query_scorer_phrase_highlighting2() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let phrase_query = PhraseQuery::from_terms(5, FIELD_NAME, ["text", "piece", "long"])?;
    let (searcher, query, hits) = test.do_searching(&mut random, phrase_query)?;

    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let highlighter = Highlighter::with_formatter(&test, scorer);
    let mut highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    assert!(
      test.num_highlights.get() == 6,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_simple_query_scorer_phrase_highlighting3() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let phrase_query = PhraseQuery::from_terms_no_slop(FIELD_NAME, ["x", "y", "z"])?;
    let (searcher, query, hits) = test.do_searching(&mut random, phrase_query)?;

    let max_num_fragments_required = 2;

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;
      let scorer = QueryScorer::with_field(query.clone(), Some(FIELD_NAME));
      let highlighter = Highlighter::with_formatter(&test, scorer);

      let mut highlighter =
        highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }

      assert!(
        test.num_highlights.get() == 3,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
    }
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_simple_span_fragmenter() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut builder = Builder::new();
    builder.add(Term::from_text(FIELD_NAME, "piece"), 0)?;
    builder.add(Term::from_text(FIELD_NAME, "text"), 2)?;
    builder.add(Term::from_text(FIELD_NAME, "very"), 5)?;
    builder.add(Term::from_text(FIELD_NAME, "long"), 6)?;
    let phrase_query = builder.build()?;
    let (searcher, query, hits) = test.do_searching(&mut random, phrase_query)?;

    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query.clone(), Some(FIELD_NAME));
    let mut highlighter =
      Highlighter::with_formatter(&test, scorer).set_text_fragmenter(SimpleSpanFragmenter::new());

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      highlighter = highlighter.set_text_fragmenter(SimpleSpanFragmenter::with_fragment_size(5));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }

    let _phrase_query = PhraseQuery::from_terms_no_slop(FIELD_NAME, ["been", "shot"])?;

    // Java's doSearching(query) searches the previous rewritten query again.
    let (searcher, query, hits) = test.do_searching(&mut random, query)?;

    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter =
      Highlighter::with_formatter(&test, scorer).set_text_fragmenter(SimpleSpanFragmenter::new());

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc = searcher.stored_fields()?.document(score_doc.doc)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test
        .analyzer
        .token_stream_from_text(FIELD_NAME, text.as_ref().into())?;

      highlighter = highlighter.set_text_fragmenter(SimpleSpanFragmenter::with_fragment_size(20));

      let result = highlighter.get_best_fragments_with_separator(
        &mut token_stream,
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }
    Ok(())
  }));
  test.tear_down_after(result)
}

// position sensitive query added after position insensitive query
#[test]
fn test_pos_term_std_term() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut boolean_query = BooleanQueryBuilder::new();
    boolean_query.add(
      TermQuery::new(Term::from_text(FIELD_NAME, "y")),
      Occur::Should,
    )?;

    let phrase_query = PhraseQuery::from_terms_no_slop(FIELD_NAME, ["x", "y", "z"])?;
    boolean_query.add(phrase_query, Occur::Should)?;

    let (searcher, query, hits) = test.do_searching(&mut random, boolean_query.build())?;

    let max_num_fragments_required = 2;

    let scorer = QueryScorer::with_field(query, Some(FIELD_NAME));
    let mut highlighter = Highlighter::with_formatter(&test, scorer);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }

      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
    }
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_query_scorer_multi_phrase_query_highlighting() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut mpqb = MultiPhraseQueryBuilder::new();

    mpqb.add_terms([
      Term::from_text(FIELD_NAME, "wordx"),
      Term::from_text(FIELD_NAME, "wordb"),
    ])?;
    mpqb.add_term(Term::from_text(FIELD_NAME, "wordy"))?;

    let (searcher, query, hits) = test.do_searching(&mut random, mpqb.build())?;

    let max_num_fragments_required = 2;
    test.assert_expected_highlight_count(
      &searcher,
      &query,
      &hits,
      max_num_fragments_required,
      6,
    )?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_query_scorer_multi_phrase_query_highlighting_with_gap() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut mpqb = MultiPhraseQueryBuilder::new();

    /*
     * The toString of MultiPhraseQuery doesn't work so well with these
     * out-of-order additions, but the Query itself seems to match accurately.
     */

    mpqb.add_terms_with_position([Term::from_text(FIELD_NAME, "wordz")], 2)?;
    mpqb.add_terms_with_position([Term::from_text(FIELD_NAME, "wordx")], 0)?;

    let (searcher, query, hits) = test.do_searching(&mut random, mpqb.build())?;

    let max_num_fragments_required = 1;
    let expected_highlights = 2;

    test.assert_expected_highlight_count(
      &searcher,
      &query,
      &hits,
      max_num_fragments_required,
      expected_highlights,
    )?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_near_span_simple_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let (searcher, query, hits) = test.do_searching(
      &mut random,
      SpanNearQuery::new(
        [
          SpanTermQuery::new(Term::from_text(FIELD_NAME, "beginning")).into(),
          SpanTermQuery::new(Term::from_text(FIELD_NAME, "kennedy")).into(),
        ],
        3,
        false,
      )?,
    )?;

    let mut helper = TestHighlightRunner::new();
    helper.run(|runner| {
      runner.mode = QUERY;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      Ok(())
    })?;

    assert!(
      test.num_highlights.get() == 2,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_simple_query_term_scorer_highlighter() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let (searcher, query, hits) = test.do_searching(
      &mut random,
      TermQuery::new(Term::from_text(FIELD_NAME, "kennedy")),
    )?;
    let highlighter = Highlighter::new(QueryTermScorer::new(query)?);
    let mut highlighter = highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));
    let max_num_fragments_required = 2;
    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }
    // Not sure we can assert anything here - just running to check we dont
    // throw any exceptions
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_span_highlighting() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let query1 = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD_NAME, "wordx")).into(),
        SpanTermQuery::new(Term::from_text(FIELD_NAME, "wordy")).into(),
      ],
      1,
      false,
    )?;
    let query2 = SpanNearQuery::new(
      [
        SpanTermQuery::new(Term::from_text(FIELD_NAME, "wordy")).into(),
        SpanTermQuery::new(Term::from_text(FIELD_NAME, "wordc")).into(),
      ],
      1,
      false,
    )?;
    let mut bquery = BooleanQueryBuilder::new();
    bquery.add(query1, Occur::Should)?;
    bquery.add(query2, Occur::Should)?;
    let (searcher, query, hits) = test.do_searching(&mut random, bquery.build())?;
    let mut helper = TestHighlightRunner::new();
    helper.run(|runner| {
      runner.mode = QUERY;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      Ok(())
    })?;
    assert!(
      test.num_highlights.get() == 7,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_not_span_simple_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let (searcher, query, hits) = test.do_searching(
      &mut random,
      SpanNotQuery::new(
        SpanNearQuery::new(
          [
            SpanTermQuery::new(Term::from_text(FIELD_NAME, "shot")).into(),
            SpanTermQuery::new(Term::from_text(FIELD_NAME, "kennedy")).into(),
          ],
          3,
          false,
        )?
        .into(),
        SpanTermQuery::new(Term::from_text(FIELD_NAME, "john")).into(),
      )?,
    )?;
    let mut helper = TestHighlightRunner::new();
    helper.run(|runner| {
      runner.mode = QUERY;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      Ok(())
    })?;
    assert!(
      test.num_highlights.get() == 4,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_fragments_simple_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);

      let (searcher, query, hits) = test.do_searching(
        &mut random,
        TermQuery::new(Term::from_text(FIELD_NAME, "kennedy")),
      )?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_fragments_constant_score() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let (searcher, query, hits) = if random.random_bool(0.5) {
        let mut bq = BooleanQueryBuilder::new();
        bq.add(
          ConstantScoreQuery::new(TermQuery::new(Term::from_text(FIELD_NAME, "kennedy"))),
          Occur::Must,
        )?;
        bq.add(
          ConstantScoreQuery::new(TermQuery::new(Term::from_text(FIELD_NAME, "kennedy"))),
          Occur::Must,
        )?;
        test.do_searching(&mut random, bq.build())?
      } else {
        test.do_searching(
          &mut random,
          ConstantScoreQuery::new(TermQuery::new(Term::from_text(FIELD_NAME, "kennedy"))),
        )?
      };

      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_fuzzy_fragments() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let fuzzy_query = FuzzyQuery::with_rewrite(
        Term::from_text(FIELD_NAME, "kinnedy"),
        2,
        FuzzyQuery::DEFAULT_PREFIX_LENGTH,
        FuzzyQuery::DEFAULT_MAX_EXPANSIONS,
        FuzzyQuery::DEFAULT_TRANSPOSITIONS,
        SCORING_BOOLEAN_REWRITE,
      )?;
      let (searcher, query, hits) = test.do_searching(&mut random, fuzzy_query)?;
      runner.do_standard_highlights_with_expand_mt(
        &test.analyzer,
        &searcher,
        &hits,
        &query,
        &test,
        true,
      )?;
      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_wild_card_fragments() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let wildcard_query = WildcardQuery::with_rewrite(
        Term::from_text(FIELD_NAME, "k?nnedy"),
        Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32,
        SCORING_BOOLEAN_REWRITE,
      )?;
      let (searcher, query, hits) = test.do_searching(&mut random, wildcard_query)?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_mid_wild_card_fragments() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let wildcard_query = WildcardQuery::with_rewrite(
        Term::from_text(FIELD_NAME, "k*dy"),
        Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32,
        SCORING_BOOLEAN_REWRITE,
      )?;
      let (searcher, query, hits) = test.do_searching(&mut random, wildcard_query)?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      assert!(
        test.num_highlights.get() == 5,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_range_fragments() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      // Need to explicitly set the QueryParser property to use TermRangeQuery
      // rather than RangeFilters
      let query = TermRangeQuery::with_rewrite(
        FIELD_NAME,
        Some(BytesRef::from("kannedy")),
        Some(BytesRef::from("kznnedy")),
        true,
        true,
        SCORING_BOOLEAN_REWRITE,
      )?;
      let (searcher, query, hits) = test.do_searching(&mut random, query)?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      assert!(
        test.num_highlights.get() == 5,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_constant_score_multi_term_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    test.num_highlights.set(0);

    let query = WildcardQuery::with_rewrite(
      Term::from_text(FIELD_NAME, "ken*"),
      Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32,
      ConstantScoreBlendedRewrite,
    )?
    .into_query();
    let searcher = new_searcher(&mut random, test.reader.clone())?;
    // can't rewrite ConstantScore if you want to highlight it -
    // it rewrites to ConstantScoreQuery which cannot be highlighted
    // query = unReWrittenQuery.rewrite(reader);
    if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
      println!("Searching for: {}", query.to_string(FIELD_NAME)?);
    }
    let hits = searcher.search(query.clone(), 1000)?;

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;
      let max_num_fragments_required = 2;
      let fragment_separator = "...";
      let scorer = QueryScorer::with_field(query.clone(), Some(FIELD_NAME));

      let highlighter = Highlighter::with_formatter(&test, scorer);
      let mut highlighter =
        highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(20));
      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        fragment_separator,
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }
    assert!(
      test.num_highlights.get() == 5,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );

    // try null field
    let hits = searcher.search(query.clone(), 1000)?;
    test.num_highlights.set(0);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;
      let max_num_fragments_required = 2;
      let fragment_separator = "...";
      let scorer = QueryScorer::with_field(query.clone(), None);

      let highlighter = Highlighter::with_formatter(&test, scorer);
      let mut highlighter =
        highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(20));
      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        fragment_separator,
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }
    assert!(
      test.num_highlights.get() == 5,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );

    // try default field
    let hits = searcher.search(query.clone(), 1000)?;
    test.num_highlights.set(0);

    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;
      let max_num_fragments_required = 2;
      let fragment_separator = "...";
      let scorer =
        QueryScorer::with_default_field(query.clone(), Some("random_field"), Some(FIELD_NAME));

      let highlighter = Highlighter::with_formatter(&test, scorer);
      let mut highlighter =
        highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(20));
      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        fragment_separator,
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }
    assert!(
      test.num_highlights.get() == 5,
      "Failed to find correct number of highlights {} found",
      test.num_highlights.get()
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_fragments_phrase() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let phrase_query = PhraseQuery::from_terms_no_slop(FIELD_NAME, ["john", "kennedy"])?;
      let (searcher, query, hits) = test.do_searching(&mut random, phrase_query)?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      // Currently highlights "John" and "Kennedy" separately
      assert!(
        test.num_highlights.get() == 2,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_fragments_query_scorer() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let clauses = [
        SpanTermQuery::new(Term::from_text("contents", "john")).into(),
        SpanTermQuery::new(Term::from_text("contents", "kennedy")).into(),
      ];
      let snq = SpanNearQuery::new(clauses, 1, true)?;
      let (searcher, query, hits) = test.do_searching(&mut random, snq)?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      // Currently highlights "John" and "Kennedy" separately
      assert!(
        test.num_highlights.get() == 2,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_off_by_one() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|_runner| {
      let query = TermQuery::new(Term::from_text("data", "help"));
      let hg =
        Highlighter::with_formatter(SimpleHTMLFormatter::new(), QueryTermScorer::new(query)?);
      let mut hg = hg.set_text_fragmenter(NullFragmenter::new());

      let match_ = hg.get_best_fragment_with_analyzer(&test.analyzer, "data", "help me [54-65]")?;
      assert_eq!(Some("<B>help</B> me [54-65]"), match_.as_deref());
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_fragments_filtered_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let clauses = [
        SpanTermQuery::new(Term::from_text("contents", "john")).into(),
        SpanTermQuery::new(Term::from_text("contents", "kennedy")).into(),
      ];
      let snq = SpanNearQuery::new(clauses, 1, true)?;
      let mut bq = BooleanQueryBuilder::new();
      bq.add(snq, Occur::Must)?;
      bq.add(
        TermRangeQuery::new_string_range("contents", Some("john"), Some("john"), true, true)?,
        Occur::Filter,
      )?;

      let (searcher, query, hits) = test.do_searching(&mut random, bq.build())?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      // Currently highlights "John" and "Kennedy" separately
      assert!(
        test.num_highlights.get() == 2,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_fragments_filtered_phrase_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let pq = PhraseQuery::from_terms_no_slop("contents", ["john", "kennedy"])?;
      let mut bq = BooleanQueryBuilder::new();
      bq.add(pq, Occur::Must)?;
      bq.add(
        TermRangeQuery::new_string_range("contents", Some("john"), Some("john"), true, true)?,
        Occur::Filter,
      )?;

      let (searcher, query, hits) = test.do_searching(&mut random, bq.build())?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      // Currently highlights "John" and "Kennedy" separately
      assert!(
        test.num_highlights.get() == 2,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_fragments_multi_term() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let mut boolean_query = BooleanQueryBuilder::new();
      boolean_query.add(
        TermQuery::new(Term::from_text(FIELD_NAME, "john")),
        Occur::Should,
      )?;
      let prefix_query =
        PrefixQuery::with_rewrite(Term::from_text(FIELD_NAME, "kenn"), SCORING_BOOLEAN_REWRITE)?;
      boolean_query.add(prefix_query, Occur::Should)?;

      let (searcher, query, hits) = test.do_searching(&mut random, boolean_query.build())?;
      runner.do_standard_highlights(&test.analyzer, &searcher, &hits, &query, &test)?;
      assert!(
        test.num_highlights.get() == 5,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_fragments_with_or() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let mut query = BooleanQueryBuilder::new();
      query.add(
        TermQuery::new(Term::from_text(FIELD_NAME, "jfk")),
        Occur::Should,
      )?;
      query.add(
        TermQuery::new(Term::from_text(FIELD_NAME, "kennedy")),
        Occur::Should,
      )?;

      let (searcher, _query, hits) = test.do_searching(&mut random, query.clone().build())?;
      runner.do_standard_highlights(
        &test.analyzer,
        &searcher,
        &hits,
        &query.build().into(),
        &test,
      )?;
      assert!(
        test.num_highlights.get() == 5,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_single_fragment() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      let (searcher, query, hits) = test.do_searching(
        &mut random,
        TermQuery::new(Term::from_text(FIELD_NAME, "kennedy")),
      )?;

      test.num_highlights.set(0);
      for score_doc in &hits.score_docs[..hits.total_hits.value()] {
        let doc_id = score_doc.doc;
        let doc = searcher.stored_fields()?.document(doc_id)?;
        let text = doc.get(FIELD_NAME)?.expect("stored text");
        let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;
        let highlighter = runner.get_highlighter(&query, Some(FIELD_NAME), &test)?;
        let mut highlighter =
          highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));
        let result = highlighter.get_best_fragment(
          HighlighterInput::from_token_source(&mut token_stream),
          &text,
        )?;
        if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
          println!("\t{}", result.as_deref().unwrap_or("null"));
        }
      }
      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );

      test.num_highlights.set(0);
      for score_doc in &hits.score_docs[..hits.total_hits.value()] {
        let doc_id = score_doc.doc;
        let doc = searcher.stored_fields()?.document(doc_id)?;
        let text = doc.get(FIELD_NAME)?.expect("stored text");
        let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;
        let mut highlighter = runner.get_highlighter(&query, Some(FIELD_NAME), &test)?;
        highlighter.get_best_fragment(
          HighlighterInput::from_token_source(&mut token_stream),
          &text,
        )?;
      }
      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );

      test.num_highlights.set(0);
      for score_doc in &hits.score_docs[..hits.total_hits.value()] {
        let doc_id = score_doc.doc;
        let doc = searcher.stored_fields()?.document(doc_id)?;
        let text = doc.get(FIELD_NAME)?.expect("stored text");
        let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;
        let mut highlighter = runner.get_highlighter(&query, Some(FIELD_NAME), &test)?;
        highlighter.get_best_fragments(
          HighlighterInput::from_token_source(&mut token_stream),
          &text,
          10,
        )?;
      }
      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_not_rewrite_multi_term_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    // field "bar": (not the field we ultimately want to extract)
    let mtq = TermRangeQuery::new(
      "bar",
      Some(BytesRef::from_string("aa")),
      Some(BytesRef::from_string("zz")),
      true,
      true,
    )?
    .into_query();
    struct Extractor<'a>(&'a Query);
    impl WeightedSpanTermExtractorBase for Extractor<'_> {
      fn extract<TS: TokenStream<Attrs = Attributes>>(
        owner: &mut WeightedSpanTermExtractor<TS, Self>,
        query: &Query,
        boost: f32,
        terms: &mut PositionCheckingMap,
      ) -> Result<()> {
        assert_eq!(owner.hook.0, query);
        WeightedSpanTermExtractorDefaults::extract(owner, query, boost, terms)
      }
    }
    let mut extractor = WeightedSpanTermExtractor::with_hook(None, Extractor(&mtq));
    extractor.set_expand_multi_term_query(true);
    extractor.set_max_doc_chars_to_analyze(51200);
    extractor.get_weighted_span_terms_for_field(
      &mtq,
      3.0,
      CannedTokenStream::new(vec![
        token::with_range(Some("aa"), 0, 2)?,
        token::with_range(Some("bb"), 2, 4)?,
      ]),
      Some("foo"),
    )?; // field "foo"
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_field_exists_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut builder = BooleanQueryBuilder::new();
    builder.add(
      TermQuery::new(Term::from_text("field", "term")),
      Occur::Must,
    )?;
    builder.add(FieldExistsQuery::new("field"), Occur::Must)?;
    let q = builder.build().into();

    let mut extractor = WeightedSpanTermExtractor::new();
    extractor.get_weighted_span_terms_for_field(
      &q,
      1.0,
      CannedTokenStream::new(vec![token::with_range(Some("term"), 0, 4)?]),
      Some("field"),
    )?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_best_single_fragment_with_weights() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      let mut w_terms = Vec::with_capacity(2);
      w_terms.push(WeightedSpanTerm::new(10.0, "hello"));

      let position_spans = [PositionSpan::new(0, 0)];
      w_terms[0].add_position_spans(&position_spans);

      w_terms.push(WeightedSpanTerm::new(1.0, "kennedy"));
      let position_spans = [PositionSpan::new(14, 14)];
      w_terms[1].add_position_spans(&position_spans);

      let highlighter = runner.get_highlighter_with_terms(&w_terms, &test)?; // new
      // Highlighter(new
      // QueryTermScorer(wTerms));
      let mut token_stream = test
        .analyzer
        .token_stream_from_text(FIELD_NAME, TEXTS[0].into())?;
      let mut highlighter =
        highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(2));

      let fragment = highlighter
        .get_best_fragment(&mut token_stream, TEXTS[0])?
        .expect("best fragment");
      let result = fragment.trim();
      assert!(
        "<B>Hello</B>" == result,
        "Failed to find best section using weighted terms. Found: [{result}]"
      );

      // readjust weights
      w_terms[1].set_weight(50.0);
      drop(token_stream);
      let mut token_stream = test
        .analyzer
        .token_stream_from_text(FIELD_NAME, TEXTS[0].into())?;
      let highlighter = runner.get_highlighter_with_terms(&w_terms, &test)?;
      let mut highlighter =
        highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(2));

      let fragment = highlighter
        .get_best_fragment(&mut token_stream, TEXTS[0])?
        .expect("best fragment");
      let result = fragment.trim();
      assert!(
        "<B>kennedy</B>" == result,
        "Failed to find best section using weighted terms. Found: {result}"
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

// tests a "complex" analyzer that produces multiple
// overlapping tokens
#[test]
fn test_overlap_analyzer() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
    let mut synonyms = HashMap::new();
    synonyms.insert("football".to_owned(), "soccer,footie".to_owned());
    let mut analyzer = SynonymAnalyzer::new(&mut random, synonyms);
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      let s = "football-soccer in the euro 2004 footie competition";

      let mut query = BooleanQueryBuilder::new();
      query.add(TermQuery::new(Term::from_text("bookid", "football")), Occur::Should)?;
      query.add(TermQuery::new(Term::from_text("bookid", "soccer")), Occur::Should)?;
      query.add(TermQuery::new(Term::from_text("bookid", "footie")), Occur::Should)?;

      let mut highlighter = runner.get_highlighter(&query.build().into(), None, &test)?;

      // Get 3 best fragments and separate with a "..."
      let mut token_stream = analyzer.token_stream_from_text("", s.into())?;

      let result = highlighter.get_best_fragments_with_separator(&mut token_stream, s, 3, "...")?;
      let expected_result = "<B>football</B>-<B>soccer</B> in the euro 2004 <B>footie</B> competition";
      assert!(
        expected_result == result,
        "overlapping analyzer should handle highlights OK, expected:{expected_result} actual:{result}"
      );
      Ok(())
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| analyzer.close()));
    IOUtils::use_or_suppress_caught_result(result, close_result)
  })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_simple_highlight() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      test.num_highlights.set(0);
      let (searcher, query, hits) = test.do_searching(
        &mut random,
        TermQuery::new(Term::from_text(FIELD_NAME, "kennedy")),
      )?;
      // new Highlighter(TestHighlighter.this, new QueryTermScorer(query));

      for score_doc in &hits.score_docs[..hits.total_hits.value()] {
        let doc = searcher.stored_fields()?.document(score_doc.doc)?;
        let text = doc.get(FIELD_NAME)?.expect("stored text");
        let mut token_stream = test
          .analyzer
          .token_stream_from_text(FIELD_NAME, text.as_ref().into())?;
        let mut highlighter = runner.get_highlighter(&query, Some(FIELD_NAME), &test)?;
        let result = highlighter.get_best_fragment(&mut token_stream, &text)?;
        if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
          println!("\t{}", result.as_deref().unwrap_or("null"));
        }
      }
      assert!(
        test.num_highlights.get() == 4,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get()
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_get_text_fragments() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      let (searcher, query, hits) = test.do_searching(
        &mut random,
        TermQuery::new(Term::from_text(FIELD_NAME, "kennedy")),
      )?;

      for score_doc in &hits.score_docs[..hits.total_hits.value()] {
        let doc_id = score_doc.doc;
        let doc = searcher.stored_fields()?.document(doc_id)?;
        let text = doc.get(FIELD_NAME)?.expect("stored text");
        let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;

        let highlighter = runner.get_highlighter(&query, Some(FIELD_NAME), &test)?; // new Highlighter(this, new
        // QueryTermScorer(query));
        let mut highlighter =
          highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(20));
        let string_results = highlighter.get_best_fragments(
          HighlighterInput::from_token_source(&mut token_stream),
          &text,
          10,
        )?;

        drop(token_stream);
        let mut token_stream = test
          .analyzer
          .token_stream_from_text(FIELD_NAME, text.as_ref().into())?;
        let fragment_results =
          highlighter.get_best_text_fragments(&mut token_stream, &text, true, 10)?;

        assert!(
          fragment_results.len() == string_results.len(),
          "Failed to find correct number of text Fragments: {} vs {}",
          fragment_results.len(),
          string_results.len()
        );
        for j in 0..string_results.len() {
          if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
            println!("{}", fragment_results[j]);
          }
          assert!(
            fragment_results[j].to_string() == string_results[j],
            "Failed to find same text Fragments: {} found",
            fragment_results[j]
          );
        }
      }
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_max_size_highlight() -> Result<()> {
  let mut random = random();
  let mut test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    // we disable MockTokenizer checks because we will forcefully limit the
    // tokenstream and call end() before incrementToken() returns false.
    // But we first need to clear the re-used tokenstream components that have enableChecks.
    // FIELD_NAME is the only analyzed field in this fixture. Rust's reuse strategy
    // requires non-null components, so clear its per-thread map before reuse.
    *test.analyzer.stored_value().reuse_strategy()? =
      ReuseStrategyEnum::PerField(PerFieldReuseStrategy::default());
    Arc::get_mut(&mut test.analyzer)
      .expect("the writer has released the analyzer")
      .set_enable_checks(false);
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
    test.num_highlights.set(0);
    let (_searcher, query, _hits) = test.do_searching(
      &mut random,
      TermQuery::new(Term::from_text(FIELD_NAME, "meat")),
    )?;
    let mut token_stream = test.analyzer.token_stream_from_text(FIELD_NAME, TEXTS[0].into())?;
    let mut highlighter = runner.get_highlighter(&query, Some(FIELD_NAME), &test)?; // new Highlighter(this, new
    // QueryTermScorer(query));
    highlighter.set_max_doc_chars_to_analyze(30);

    highlighter.get_best_fragment(&mut token_stream, TEXTS[0])?;
    assert!(
      test.num_highlights.get() == 0,
      "Setting MaxDocBytesToAnalyze should have prevented us from finding matches for this record: {} found",
      test.num_highlights.get()
    );
    Ok(())
  })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_max_size_highlight_truncates() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      let good_word = "goodtoken";
      let stop_words = CharacterRunAutomaton::new(Automata::make_string("stoppedtoken")?)?;
      // we disable MockTokenizer checks because we will forcefully limit the
      // tokenstream and call end() before incrementToken() returns false.
      let mut analyzer = MockAnalyzer::with_filter(&mut random, SIMPLE.clone(), true, stop_words);
      analyzer.set_enable_checks(false);
      let query = TermQuery::new(Term::from_text("data", good_word));

      let mut sb = String::new();
      sb.push_str(good_word);
      for _ in 0..10000 {
        sb.push(' ');
        // only one stopword
        sb.push_str("stoppedtoken");
      }
      let fm = SimpleHTMLFormatter::new();
      let hg = runner.get_highlighter(&query.into(), Some("data"), fm)?; // new Highlighter(fm,
      // new
      // QueryTermScorer(query));
      let mut hg = hg.set_text_fragmenter(NullFragmenter::new());
      hg.set_max_doc_chars_to_analyze(100);
      let match_ = hg
        .get_best_fragment_with_analyzer(&analyzer, "data", &sb)?
        .expect("best fragment");
      assert!(
        match_.encode_utf16().count() < hg.get_max_doc_chars_to_analyze() as usize,
        "Matched text should be no more than 100 chars in length "
      );

      // add another tokenized word to the overrall length - but set way
      // beyond
      // the length of text under consideration (after a large slug of stop
      // words
      // + whitespace)
      sb.push(' ');
      sb.push_str(good_word);
      let match_ = hg
        .get_best_fragment_with_analyzer(&analyzer, "data", &sb)?
        .expect("best fragment");
      assert!(
        match_.encode_utf16().count() < hg.get_max_doc_chars_to_analyze() as usize,
        "Matched text should be no more than 100 chars in length "
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_max_size_end_highlight() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let mut helper = TestHighlightRunner::new();
    helper.start(|runner| {
      let stop_words = CharacterRunAutomaton::new(RegExp::from_string("i[nt]")?.to_automaton()?)?;
      let query = TermQuery::new(Term::from_text("text", "searchterm"));

      let text = "this is a text with searchterm in it";
      let fm = SimpleHTMLFormatter::new();
      let hg = runner.get_highlighter(&query.into(), Some("text"), fm)?;
      let mut hg = hg.set_text_fragmenter(NullFragmenter::new());
      hg.set_max_doc_chars_to_analyze(36);
      let match_ = hg
        .get_best_fragment_with_analyzer(
          &MockAnalyzer::with_filter(&mut random, SIMPLE.clone(), true, stop_words),
          "text",
          text,
        )?
        .expect("best fragment");
      assert!(
        match_.ends_with("in it"),
        "Matched text should contain remainder of text after highlighted query "
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_highlighter_with_phrase_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let field_name = "substring";

    let query =
      PhraseQuery::from_bytes_no_slop(field_name, [BytesRef::<Vec<u8>>::from_string("uchu")])?;

    test.assert_highlighting(
      query.into_query(),
      SimpleHTMLFormatter::with_tags("<b>", "</b>"),
      "Buchung",
      "B<b>uchu</b>ng",
      field_name,
    )?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_highlighter_with_multi_phrase_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let field_name = "substring";

    let mut builder = MultiPhraseQuery::builder();
    builder.add_term(Term::from_text(field_name, "uchu"))?;
    let mpq = builder.build();

    test.assert_highlighting(
      mpq.into_query(),
      SimpleHTMLFormatter::with_tags("<b>", "</b>"),
      "Buchung",
      "B<b>uchu</b>ng",
      field_name,
    )?;
    Ok(())
  }));
  test.tear_down_after(result)
}

impl TestHighlighter {
  fn assert_highlighting<F: Formatter>(
    &self,
    query: Query,
    formatter: F,
    text: &str,
    expected: &str,
    field_name: &str,
  ) -> Result<()> {
    struct NGramAnalyzer {
      stored_value: AnalyzerStoredValue,
    }

    impl Analyzer for NGramAnalyzer {
      fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
        let tokenizer = NGramTokenizer::with_grams(4, 4)?;
        Ok(TokenStreamComponents::new(
          Box::new(tokenizer) as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
          None,
        ))
      }

      fn stored_value(&self) -> &AnalyzerStoredValue {
        &self.stored_value
      }
    }

    crate::impl_analyzer_close!(NGramAnalyzer);
    let analyzer = NGramAnalyzer {
      stored_value: AnalyzerStoredValue::global(),
    };

    let fragment_scorer = QueryScorer::with_field(query, Some(field_name));

    let highlighter = Highlighter::with_formatter(formatter, fragment_scorer);
    let mut highlighter =
      highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(100));
    let fragment = highlighter.get_best_fragment_with_analyzer(&analyzer, field_name, text)?;

    assert_eq!(Some(expected), fragment.as_deref());
    Ok(())
  }
}

#[test]
fn test_un_rewritten_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    TestHighlightRunner::new().start(|runner| {
      test.num_highlights.set(0);
      // test to show how rewritten query can still be used
      let searcher = new_searcher(&mut random, test.reader.clone())?;

      let mut query = BooleanQueryBuilder::new();
      query.add(
        WildcardQuery::new(Term::from_text(FIELD_NAME, "jf?"))?,
        Occur::Should,
      )?;
      query.add(
        WildcardQuery::new(Term::from_text(FIELD_NAME, "kenned*"))?,
        Occur::Should,
      )?;

      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("Searching with primitive query");
      }
      // forget to set this and...
      // query=query.rewrite(reader);
      let hits = searcher.search(query.clone().build(), 1000)?;

      // create an instance of the highlighter with the tags used to surround
      // highlighted text
      // QueryHighlightExtractor highlighter = new
      // QueryHighlightExtractor(this,
      // query, new StandardAnalyzer(TEST_VERSION));

      let max_num_fragments_required = 3;

      for score_doc in &hits.score_docs[..hits.total_hits.value()] {
        let doc_id = score_doc.doc;
        let doc = searcher.stored_fields()?.document(doc_id)?;
        let text = doc.get(FIELD_NAME)?.expect("stored text");
        let mut token_stream = test.get_any_token_stream(&searcher, FIELD_NAME, doc_id)?;
        let highlighter = runner.get_highlighter_with_expand_multi_term(
          &query.clone().build().into_query(),
          Some(FIELD_NAME),
          &test,
          false,
        )?;

        let mut highlighter =
          highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));

        let highlighted_text = highlighter.get_best_fragments_with_separator(
          HighlighterInput::from_token_source(&mut token_stream),
          &text,
          max_num_fragments_required,
          "...",
        )?;

        if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
          println!("{highlighted_text}");
        }
      }
      // We expect to have zero highlights if the query is multi-terms and is
      // not
      // rewritten!
      assert!(
        test.num_highlights.get() == 0,
        "Failed to find correct number of highlights {} found",
        test.num_highlights.get(),
      );
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_no_fragments() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    TestHighlightRunner::new().start(|runner| {
      let (_, query, _) = test.do_searching(
        &mut random,
        TermQuery::new(Term::from_text(
          FIELD_NAME,
          "aninvalidquerywhichshouldyieldnoresults",
        )),
      )?;

      for text in TEXTS {
        let mut token_stream = test
          .analyzer
          .token_stream_from_text(FIELD_NAME, text.into())?;
        let mut highlighter = runner.get_highlighter(&query, Some(FIELD_NAME), &test)?;
        let result = highlighter.get_best_fragment(&mut token_stream, text)?;
        assert!(
          result.is_none(),
          "The highlight result should be null for text with no query terms",
        );
      }
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

// Demonstrates creation of an XHTML compliant doc using new encoding facilities.
#[test]
fn test_encoding() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let raw_doc_content = "\"Smith & sons' prices < 3 and >4\" claims article";
    // run the highlighter on the raw content (scorer does not score any tokens
    // for
    // highlighting but scores a single fragment for selection
    struct FragmentScorer;

    impl Scorer for FragmentScorer {
      type Stream<TS: TokenStream<Attrs = Attributes>> = TS;

      fn start_fragment(&mut self, _new_fragment: &TextFragment<&str>) {}

      fn get_token_score(&mut self, _attributes: &mut Attributes) -> Result<f32> {
        Ok(0.0)
      }

      fn get_fragment_score(&self) -> f32 {
        1.0
      }

      fn init<TS: TokenStream<Attrs = Attributes>>(
        &mut self,
        token_stream: TS,
      ) -> Result<(Option<TS>, Self::Stream<TS>)> {
        Ok((None, token_stream))
      }
    }

    let highlighter =
      Highlighter::with_formatter_and_encoder(&test, SimpleHTMLEncoder::new(), FragmentScorer);
    let mut highlighter =
      highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(2000));
    let mut token_stream = test
      .analyzer
      .token_stream_from_text(FIELD_NAME, raw_doc_content.into())?;

    let encoded_snippet =
      highlighter.get_best_fragments_with_separator(&mut token_stream, raw_doc_content, 1, "")?;
    // An ugly bit of XML creation:
    let xhtml = format!(
      concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"en\" lang=\"en\">\n",
        "<head>\n",
        "<title>My Test HTML Document</title>\n",
        "</head>\n",
        "<body>\n",
        "<h2>",
        "{}",
        "</h2>\n",
        "</body>\n",
        "</html>",
      ),
      encoded_snippet,
    );
    // now an ugly built of XML parsing to test the snippet is encoded OK
    let doc = roxmltree::Document::parse(&xhtml).expect("valid XHTML");
    let root = doc.root_element();
    let body = root
      .descendants()
      .find(|node| node.has_tag_name("body"))
      .expect("body element");
    let h2 = body
      .descendants()
      .find(|node| node.has_tag_name("h2"))
      .expect("h2 element");
    let decoded_snippet = h2
      .first_child()
      .and_then(|node| node.text())
      .expect("h2 text node");
    assert_eq!(
      raw_doc_content, decoded_snippet,
      "XHTML Encoding should have worked:"
    );
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_field_specific_highlighting() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    TestHighlightRunner::new().start(|runner| {
      let doc_main_text = "fred is one of the people";

      let mut query = BooleanQueryBuilder::new();
      query.add(
        TermQuery::new(Term::from_text(FIELD_NAME, "fred")),
        Occur::Should,
      )?;
      query.add(
        TermQuery::new(Term::from_text("category", "people")),
        Occur::Should,
      )?;

      // highlighting respects fieldnames used in query

      let field_specific_scorer = match runner.mode {
        QUERY => RunnerScorer::Query(Box::new(QueryScorer::with_field(
          query.clone().build(),
          Some(FIELD_NAME),
        ))),
        QUERY_TERM => RunnerScorer::Term(QueryTermScorer::with_field(
          query.clone().build(),
          Some("contents"),
        )?),
        _ => {
          return Err(LuceneError::illegal_argument(
            "'fragmentScorer' must not be null",
          ));
        },
      };
      let field_specific_highlighter =
        Highlighter::with_formatter(SimpleHTMLFormatter::new(), field_specific_scorer);
      let mut field_specific_highlighter =
        field_specific_highlighter.set_text_fragmenter(NullFragmenter::new());
      let result = field_specific_highlighter.get_best_fragment_with_analyzer(
        &test.analyzer,
        FIELD_NAME,
        doc_main_text,
      )?;
      assert_eq!(
        result.as_deref(),
        Some("<B>fred</B> is one of the people"),
        "Should match"
      );

      // highlighting does not respect fieldnames used in query
      let field_in_specific_scorer = match runner.mode {
        QUERY => RunnerScorer::Query(Box::new(QueryScorer::with_field(query.build(), None))),
        QUERY_TERM => RunnerScorer::Term(QueryTermScorer::new(query.build())?),
        _ => {
          return Err(LuceneError::illegal_argument(
            "'fragmentScorer' must not be null",
          ));
        },
      };

      let field_in_specific_highlighter =
        Highlighter::with_formatter(SimpleHTMLFormatter::new(), field_in_specific_scorer);
      let mut field_in_specific_highlighter =
        field_in_specific_highlighter.set_text_fragmenter(NullFragmenter::new());
      let result = field_in_specific_highlighter.get_best_fragment_with_analyzer(
        &test.analyzer,
        FIELD_NAME,
        doc_main_text,
      )?;
      assert_eq!(
        result.as_deref(),
        Some("<B>fred</B> is one of the <B>people</B>"),
        "Should match"
      );

      test.reader.close()?;
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

impl TestHighlighter {
  fn get_ts2(&self) -> Result<impl TokenStream<Attrs = Attributes>> {
    // String s = "Hi-Speed10 foo";
    struct TokenStream2 {
      // An index range avoids a self-reference from the iterator into lst.
      iter: std::ops::Range<usize>,
      lst: Vec<Token>,
      attributes: Attributes,
    }

    let attributes = default_attribute()?;
    let mut lst = Vec::new();
    let mut t = Self::create_token("hi", 0, 2)?;
    t.set_position_increment(1)?;
    lst.push(t);
    let mut t = Self::create_token("hispeed", 0, 8)?;
    t.set_position_increment(1)?;
    lst.push(t);
    let mut t = Self::create_token("speed", 3, 8)?;
    t.set_position_increment(0)?;
    lst.push(t);
    let mut t = Self::create_token("10", 8, 10)?;
    t.set_position_increment(1)?;
    lst.push(t);
    let mut t = Self::create_token("foo", 11, 14)?;
    t.set_position_increment(1)?;
    lst.push(t);
    let iter = 0..lst.len();

    impl TokenStream for TokenStream2 {
      type Attrs = Attributes;

      fn increment_token(&mut self) -> Result<bool> {
        if let Some(i) = self.iter.next() {
          let token = &mut self.lst[i];
          self.attributes.clear_attributes()?;
          self
            .attributes
            .set_empty()?
            .append_term_attribute(Some(token))?;
          self
            .attributes
            .set_position_increment(token.get_position_increment()?)?;
          self
            .attributes
            .set_offset(token.start_offset()?, token.end_offset()?)?;
          return Ok(true);
        }
        Ok(false)
      }

      fn reset(&mut self) -> Result<()> {
        self.default_reset()?;
        self.iter = 0..self.lst.len();
        Ok(())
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

    impl Closeable for TokenStream2 {}

    Ok(TokenStream2 {
      iter,
      lst,
      attributes,
    })
  }

  // same token-stream as above, but the bigger token comes first this time
  fn get_ts2a(&self) -> Result<impl TokenStream<Attrs = Attributes>> {
    // String s = "Hi-Speed10 foo";
    struct TokenStream2a {
      // An index range avoids a self-reference from the iterator into lst.
      iter: std::ops::Range<usize>,
      lst: Vec<Token>,
      attributes: Attributes,
    }

    let attributes = default_attribute()?;
    let mut lst = Vec::new();
    let mut t = Self::create_token("hispeed", 0, 8)?;
    t.set_position_increment(1)?;
    lst.push(t);
    let mut t = Self::create_token("hi", 0, 2)?;
    t.set_position_increment(0)?;
    lst.push(t);
    let mut t = Self::create_token("speed", 3, 8)?;
    t.set_position_increment(1)?;
    lst.push(t);
    let mut t = Self::create_token("10", 8, 10)?;
    t.set_position_increment(1)?;
    lst.push(t);
    let mut t = Self::create_token("foo", 11, 14)?;
    t.set_position_increment(1)?;
    lst.push(t);
    let iter = 0..lst.len();

    impl TokenStream for TokenStream2a {
      type Attrs = Attributes;

      fn increment_token(&mut self) -> Result<bool> {
        if let Some(i) = self.iter.next() {
          let token = &mut self.lst[i];
          self.attributes.clear_attributes()?;
          self
            .attributes
            .set_empty()?
            .append_term_attribute(Some(token))?;
          self
            .attributes
            .set_position_increment(token.get_position_increment()?)?;
          self
            .attributes
            .set_offset(token.start_offset()?, token.end_offset()?)?;
          return Ok(true);
        }
        Ok(false)
      }

      fn reset(&mut self) -> Result<()> {
        self.default_reset()?;
        self.iter = 0..self.lst.len();
        Ok(())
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

    impl Closeable for TokenStream2a {}

    Ok(TokenStream2a {
      iter,
      lst,
      attributes,
    })
  }
}

#[test]
fn test_overlap_analyzer2() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    TestHighlightRunner::new().start(|runner| {
      let s = "Hi-Speed10 foo";

      let query = TermQuery::new(Term::from_text("text", "foo")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2()?, s, 3, "...")?;
      assert_eq!("Hi-Speed10 <B>foo</B>", result);

      let query = TermQuery::new(Term::from_text("text", "10")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2()?, s, 3, "...")?;
      assert_eq!("Hi-Speed<B>10</B> foo", result);

      let query = TermQuery::new(Term::from_text("text", "hi")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2()?, s, 3, "...")?;
      assert_eq!("<B>Hi</B>-Speed10 foo", result);

      let query = TermQuery::new(Term::from_text("text", "speed")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2()?, s, 3, "...")?;
      assert_eq!("Hi-<B>Speed</B>10 foo", result);

      let query = TermQuery::new(Term::from_text("text", "hispeed")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2()?, s, 3, "...")?;
      assert_eq!("<B>Hi-Speed</B>10 foo", result);

      let mut boolean_query = BooleanQueryBuilder::new();
      boolean_query.add(TermQuery::new(Term::from_text("text", "hi")), Occur::Should)?;
      boolean_query.add(
        TermQuery::new(Term::from_text("text", "speed")),
        Occur::Should,
      )?;

      let query = boolean_query.clone().build().into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2()?, s, 3, "...")?;
      assert_eq!("<B>Hi-Speed</B>10 foo", result);

      // ///////////////// same tests, just put the bigger overlapping token
      // first
      let query = TermQuery::new(Term::from_text("text", "foo")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2a()?, s, 3, "...")?;
      assert_eq!("Hi-Speed10 <B>foo</B>", result);

      let query = TermQuery::new(Term::from_text("text", "10")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2a()?, s, 3, "...")?;
      assert_eq!("Hi-Speed<B>10</B> foo", result);

      let query = TermQuery::new(Term::from_text("text", "hi")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2a()?, s, 3, "...")?;
      assert_eq!("<B>Hi</B>-Speed10 foo", result);

      let query = TermQuery::new(Term::from_text("text", "speed")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2a()?, s, 3, "...")?;
      assert_eq!("Hi-<B>Speed</B>10 foo", result);

      let query = TermQuery::new(Term::from_text("text", "hispeed")).into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2a()?, s, 3, "...")?;
      assert_eq!("<B>Hi-Speed</B>10 foo", result);

      let query = boolean_query.build().into_query();
      let mut highlighter = runner.get_highlighter(&query, Some("text"), &test)?;
      let result =
        highlighter.get_best_fragments_with_separator(&mut test.get_ts2a()?, s, 3, "...")?;
      assert_eq!("<B>Hi-Speed</B>10 foo", result);
      Ok(())
    })?;
    Ok(())
  }));
  test.tear_down_after(result)
}

#[test]
fn test_weighted_terms_with_deletes() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    test.make_index(&mut random)?;
    test.delete_document(&mut random)?;
    test.search_index(&mut random)?;
    Ok(())
  }));
  test.tear_down_after(result)
}

impl TestHighlighter {
  fn make_index<R: Rng>(&self, random: &mut R) -> Result<()> {
    let writer = IndexWriter::new(
      self.dir1.clone(),
      IndexWriterConfig::with_analyzer(MockAnalyzer::with_automaton(
        random,
        WHITESPACE.clone(),
        false,
      ))?,
    )?;
    writer.add_document(Self::doc(
      "t_text1",
      "random words for highlighting tests del",
      &self.field_type,
    )?)?;
    writer.add_document(Self::doc(
      "t_text1",
      "more random words for second field del",
      &self.field_type,
    )?)?;
    writer.add_document(Self::doc(
      "t_text1",
      "random words for highlighting tests del",
      &self.field_type,
    )?)?;
    writer.add_document(Self::doc(
      "t_text1",
      "more random words for second field",
      &self.field_type,
    )?)?;
    writer.force_merge(1)?;
    writer.close()
  }

  fn delete_document<R: Rng>(&self, random: &mut R) -> Result<()> {
    let mut config = IndexWriterConfig::with_analyzer(MockAnalyzer::with_automaton(
      random,
      WHITESPACE.clone(),
      false,
    ))?;
    config.set_open_mode(OpenMode::Append);
    let writer = IndexWriter::new(self.dir1.clone(), config)?;
    writer.delete_documents_with_terms([Term::from_text("t_text1", "del")])?;
    // To see negative idf, keep comment the following line
    // writer.force_merge(1)?;
    writer.close()
  }

  fn search_index<R: Rng>(&self, random: &mut R) -> Result<()> {
    let query = TermQuery::new(Term::from_text("t_text1", "random"));
    let reader = Arc::new(directory_reader::open(self.dir1.clone())?);
    let searcher = new_searcher(random, reader.clone())?;
    // This scorer can return negative idf -> null fragment
    let scorer = QueryTermScorer::with_reader(
      query.clone(),
      searcher.get_index_reader().clone(),
      Some("t_text1"),
    )?;
    // This scorer doesn't use idf (patch version)
    // let scorer = QueryTermScorer::with_field(query.clone(), Some("t_text1"))?;
    let mut h = Highlighter::new(scorer);

    let hits = searcher.search(query, 10)?;
    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc = searcher.stored_fields()?.document(score_doc.doc)?;
      let result = h.get_best_fragment_with_analyzer(
        &self.a,
        "t_text1",
        &doc.get("t_text1")?.expect("stored text"),
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("result:{}", result.as_deref().unwrap_or("null"));
      }
      assert_eq!(
        Some("more <B>random</B> words for second field"),
        result.as_deref()
      );
    }
    reader.close()
  }
}

// We can highlight based on payloads. It's supported both via term vectors and MemoryIndex since
// Lucene 5.
#[test]
fn test_payload_query() -> Result<()> {
  let mut random = random();
  let test = TestHighlighter::set_up(&mut random)?;
  let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
    let text = "random words and words"; // "words" at positions 1 & 4

    let analyzer = Arc::new(MockPayloadAnalyzer::new()); // sets payload to "pos: X" (where X is position #)
    let writer = IndexWriter::new(
      test.dir1.clone(),
      IndexWriterConfig::with_analyzer(AnalyzerEnum::Custom(Box::new(analyzer.clone())))?,
    )?;
    let write_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      writer.delete_all()?;
      let mut doc = Document::new();

      doc.add(Field::from_string(
        FIELD_NAME,
        text,
        test.field_type.clone(),
      )?);
      writer.add_document(doc)?;
      writer.commit()?;
      Ok(())
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| writer.close()));
    IOUtils::use_or_suppress_caught_result(write_result, close_result)?;

    let reader = Arc::new(directory_reader::open(test.dir1.clone())?);
    let read_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      let query = SpanPayloadCheckQuery::new(
        SpanTermQuery::new(Term::from_text(FIELD_NAME, "words")).into(),
        vec![Some(BytesRef::from_string("pos: 1"))], // just match the first "word" occurrence
      );
      let searcher = new_searcher(&mut random, reader.clone())?;
      let mut scorer = QueryScorer::with_reader(
        query.clone(),
        searcher.get_index_reader().clone(),
        Some(FIELD_NAME),
      );
      scorer.set_use_payloads(true);
      let mut h = Highlighter::new(scorer);

      let hits = searcher.search(query, 10)?;
      assert_eq!(1, hits.score_docs.len());
      #[allow(deprecated)]
      let mut stream =
        TokenSources::get_any_token_stream(searcher.get_index_reader(), 0, FIELD_NAME, &analyzer)?;
      let result = if random.random_bool(0.5) {
        let mut stream = CachingTokenFilter::new(stream); // conceals detection of TokenStreamFromTermVector
        h.get_best_fragment(&mut stream, text)?
      } else {
        h.get_best_fragment(HighlighterInput::from_token_source(&mut stream), text)?
      };
      assert_eq!(Some("random <B>words</B> and words"), result.as_deref()); // only highlight first "word"
      Ok(())
    }));
    let close_result = catch_unwind(AssertUnwindSafe(|| reader.close()));
    IOUtils::use_or_suppress_caught_result(read_result, close_result)?;
    Ok(())
  }));
  test.tear_down_after(result)
}

impl Formatter for &TestHighlighter {
  fn highlight_term<'a>(&mut self, original_text: &'a str, group: &TokenGroup) -> Cow<'a, str> {
    if group.get_total_score() <= 0.0 {
      return Cow::Borrowed(original_text);
    }
    self.num_highlights.set(self.num_highlights.get() + 1); // update stats used in assertions
    Cow::Owned(format!("<B>{original_text}</B>"))
  }
}

impl TestHighlighter {
  fn do_searching<R: Rng, Q: IntoQuery>(
    &self,
    random: &mut R,
    un_re_written_query: Q,
  ) -> Result<(DefaultIndexSearchCRShared, Query, TopDocs<ScoreDoc>)> {
    let searcher = new_searcher(random, self.reader.clone())?;
    // for any multi-term queries to work (prefix, wildcard, range,fuzzy etc)
    // you must use a rewritten query!
    let un_re_written_query = un_re_written_query.into_query();
    let query = un_re_written_query
      .rewrite(&searcher)?
      .unwrap_or(un_re_written_query);
    if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
      println!("Searching for: {}", query.to_string(FIELD_NAME)?);
    }
    let hits = searcher.search(query.clone(), 1000)?;
    Ok((searcher, query, hits))
  }

  fn assert_expected_highlight_count(
    &self,
    searcher: &DefaultIndexSearchCRShared,
    query: &Query,
    hits: &TopDocs<ScoreDoc>,
    max_num_fragments_required: i32,
    expected_highlights: i32,
  ) -> Result<()> {
    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc = searcher.stored_fields()?.document(score_doc.doc)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let mut token_stream = self
        .analyzer
        .token_stream_from_text(FIELD_NAME, text.as_ref().into())?;
      let scorer = QueryScorer::with_field(query.clone(), Some(FIELD_NAME));
      let highlighter = Highlighter::with_formatter(self, scorer);
      let mut highlighter =
        highlighter.set_text_fragmenter(SimpleFragmenter::with_fragment_size(40));
      let result = highlighter.get_best_fragments_with_separator(
        &mut token_stream,
        &text,
        max_num_fragments_required,
        "...",
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }

      assert!(
        self.num_highlights.get() == expected_highlights,
        "Failed to find correct number of highlights {} found",
        self.num_highlights.get()
      );
    }
    Ok(())
  }

  fn set_up<R: Rng>(random: &mut R) -> Result<Self> {
    let mut field_type_tv = FieldType::from_ref(&*TYPE_STORED)?;
    field_type_tv.set_store_term_vectors(true)?;
    field_type_tv.set_store_term_vector_positions(true)?;
    field_type_tv.set_store_term_vector_payloads(true)?;
    field_type_tv.set_store_term_vector_offsets(true)?;
    field_type_tv.freeze();

    // Not many use this setup:
    let a = MockAnalyzer::with_automaton(random, WHITESPACE.clone(), false);
    let dir1 = new_directory_shared(random)?;

    // Most tests use this setup:
    let analyzer = Arc::new(MockAnalyzer::with_filter(
      random,
      SIMPLE.clone(),
      true,
      ENGLISH_STOPSET.clone(),
    ));
    let dir2 = new_directory_shared(random)?;
    let field_type = if random.random_bool(0.5) {
      field_type_tv
    } else {
      TYPE_STORED.clone()
    };
    let mut config = new_index_writer_config_with_analyzer(
      random,
      AnalyzerEnum::Custom(Box::new(analyzer.clone())),
    )?;
    config.set_merge_policy(new_log_merge_policy(random)?);
    let writer = IndexWriter::new(dir2.clone(), config)?;

    for text in TEXTS {
      writer.add_document(Self::doc(FIELD_NAME, text, &field_type)?)?;
    }

    // a few tests need other docs...:
    let mut doc = Document::new();
    doc.add(IntPoint::new(NUMERIC_FIELD_NAME, [1])?);
    doc.add(StoredField::from_i32(NUMERIC_FIELD_NAME, 1)?);
    writer.add_document(doc)?;

    let mut doc = Document::new();
    doc.add(IntPoint::new(NUMERIC_FIELD_NAME, [3])?);
    doc.add(StoredField::from_i32(NUMERIC_FIELD_NAME, 3)?);
    writer.add_document(doc)?;

    let mut doc = Document::new();
    doc.add(IntPoint::new(NUMERIC_FIELD_NAME, [5])?);
    doc.add(StoredField::from_i32(NUMERIC_FIELD_NAME, 5)?);
    writer.add_document(doc)?;

    let mut doc = Document::new();
    doc.add(IntPoint::new(NUMERIC_FIELD_NAME, [7])?);
    doc.add(StoredField::from_i32(NUMERIC_FIELD_NAME, 7)?);
    writer.add_document(doc)?;

    let child_doc = Self::doc(FIELD_NAME, "child document", &field_type)?;
    let parent_doc = Self::doc(FIELD_NAME, "parent document", &field_type)?;
    writer.add_documents([child_doc, parent_doc])?;

    writer.force_merge(1)?;
    writer.close()?;
    let reader = Arc::new(directory_reader::open(dir2.clone())?);

    // Misc:
    let num_highlights = Cell::new(0);
    Ok(Self {
      reader,
      dir1,
      num_highlights,
      analyzer,
      dir2,
      a,
      field_type,
    })
  }

  fn tear_down(&self) -> Result<()> {
    self.reader.close()?;
    self.dir1.close()?;
    self.dir2.close()
  }

  // JUnit tears down every fixture after the test body, outside both runner modes.
  fn tear_down_after(&self, result: CaughtResult) -> Result<()> {
    let close_result = catch_unwind(AssertUnwindSafe(|| self.tear_down()));
    IOUtils::finally_caught_result(result, close_result)
  }

  fn doc(name: &'static str, value: &str, field_type: &FieldType) -> Result<Document> {
    let mut d = Document::new();
    d.add(Field::from_string(name, value, field_type.clone())?); // fieldType is randomly chosen for term vectors in setUp
    Ok(d)
  }
}

impl TestHighlighter {
  fn create_token(term: &str, start: i32, offset: i32) -> Result<Token> {
    token::with_range(Some(term), start, offset)
  }
}

// ===================================================================
// ========== BEGIN TEST SUPPORTING CLASSES
// ========== THESE LOOK LIKE, WITH SOME MORE EFFORT THESE COULD BE
// ========== MADE MORE GENERALLY USEFUL.
// TODO - make synonyms all interchangeable with each other and produce
// a version that does hyponyms - the "is a specialised type of ...."
// so that car = audi, bmw and volkswagen but bmw != audi so different
// behaviour to synonyms
// ===================================================================

struct SynonymAnalyzer {
  synonyms: Arc<HashMap<String, String>>,
  // MockTokenizer takes an owned RNG in Rust.
  seed: u64,
  stored_value: AnalyzerStoredValue,
}

impl SynonymAnalyzer {
  fn new<R: Rng>(random: &mut R, synonyms: HashMap<String, String>) -> Self {
    Self {
      synonyms: Arc::new(synonyms),
      seed: random.random(),
      stored_value: AnalyzerStoredValue::global(),
    }
  }
}

impl Analyzer for SynonymAnalyzer {
  /*
   * (non-Javadoc)
   *
   * @see org.apache.lucene.analysis.Analyzer#tokenStream(java.lang.String,
   *      java.io.Reader)
   */
  fn create_components(&self, _arg0: &str) -> Result<TokenStreamComponents> {
    let stream = MockTokenizer::with_default_max_token_length(
      random_from_seed(self.seed),
      SIMPLE.clone(),
      true,
    );
    // MockTokenizer's packed attributes include term, position increment and offset.
    Ok(TokenStreamComponents::new(
      Box::new(SynonymTokenizer::new(stream, self.synonyms.clone())?)
        as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>,
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(SynonymAnalyzer);

/// Expands a token stream with synonyms (TODO - make the synonyms analyzed by choice of analyzer)
struct SynonymTokenizer<TS> {
  real_stream: TS,
  current_real_token: Option<Token>,
  synonyms: Arc<HashMap<String, String>>,
  st: Option<std::vec::IntoIter<String>>,
  // Read the real stream's attributes from real_stream; the output has its own set.
  attributes: Attributes,
}

impl<TS> SynonymTokenizer<TS> {
  fn new(real_stream: TS, synonyms: Arc<HashMap<String, String>>) -> Result<Self> {
    Ok(Self {
      real_stream,
      current_real_token: None,
      synonyms,
      st: None,
      attributes: default_attribute()?,
    })
  }
}

impl<TS: TokenStream<Attrs = Attributes>> TokenStream for SynonymTokenizer<TS> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    match self.current_real_token.as_ref() {
      None => {
        let next = self.real_stream.increment_token()?;
        if !next {
          return Ok(false);
        }
        // Token nextRealToken = new Token(, offsetAtt.startOffset(), offsetAtt.endOffset());
        self.attributes.clear_attributes()?;
        let real = self.real_stream.get_attribute_source();
        self
          .attributes
          .copy_buffer(real.buffer()?, 0, real.length()?)?;
        self
          .attributes
          .set_offset(real.start_offset()?, real.end_offset()?)?;
        self
          .attributes
          .set_position_increment(real.get_position_increment()?)?;

        let term: String = real.buffer()?[..real.length()?].iter().collect();
        let Some(expansions) = self.synonyms.get(&term) else {
          return Ok(true);
        };
        let st = expansions
          .split(',')
          .filter(|tok| !tok.is_empty())
          .map(str::to_owned)
          .collect::<Vec<_>>()
          .into_iter();
        let has_more_tokens = !st.as_slice().is_empty();
        self.st = Some(st);
        if has_more_tokens {
          let mut current_real_token = token::new()?;
          current_real_token.set_offset(real.start_offset()?, real.end_offset()?)?;
          current_real_token.copy_buffer(real.buffer()?, 0, real.length()?)?;
          self.current_real_token = Some(current_real_token);
        }

        Ok(true)
      },
      Some(current_real_token) => {
        let st = self.st.as_mut().expect("pending synonyms");
        let tok = st.next().expect("next synonym");
        self.attributes.clear_attributes()?;
        self.attributes.set_empty()?.append_str(Some(&tok))?;
        self.attributes.set_offset(
          current_real_token.start_offset()?,
          current_real_token.end_offset()?,
        )?;
        self.attributes.set_position_increment(0)?;
        if st.as_slice().is_empty() {
          self.current_real_token = None;
          self.st = None;
        }
        Ok(true)
      },
    }
  }

  fn reset(&mut self) -> Result<()> {
    self.default_reset()?;
    self.real_stream.reset()?;
    self.current_real_token = None;
    self.st = None;
    Ok(())
  }

  fn end(&mut self) -> Result<()> {
    self.default_end()?;
    self.real_stream.end()
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    &self.attributes
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    &mut self.attributes
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.real_stream.set_reader(input)
  }
}

impl<TS: TokenStream<Attrs = Attributes>> Closeable for SynonymTokenizer<TS> {
  fn close(&mut self) -> Result<()> {
    self.real_stream.close()
  }
}

// Java's TestHighlightRunner chooses the Scorer implementation at run time.
enum RunnerScorer {
  Query(Box<QueryScorer>),
  Term(QueryTermScorer),
}

impl Scorer for RunnerScorer {
  type Stream<TS: TokenStream<Attrs = Attributes>> = <QueryScorer as Scorer>::Stream<TS>;

  fn init<TS: TokenStream<Attrs = Attributes>>(
    &mut self,
    token_stream: TS,
  ) -> Result<(Option<TS>, Self::Stream<TS>)> {
    match self {
      Self::Query(scorer) => Scorer::init(scorer.as_mut(), token_stream),
      Self::Term(scorer) => Scorer::init(scorer, token_stream)
        .map(|(original, stream)| (original, TokenStreamEnum2::A(stream))),
    }
  }

  fn init_with_input<TS: TokenStream<Attrs = Attributes>>(
    &mut self,
    input: HighlighterInput<TS>,
  ) -> Result<(Option<TS>, Self::Stream<TS>)> {
    match self {
      Self::Query(scorer) => Scorer::init_with_input(scorer.as_mut(), input),
      Self::Term(scorer) => Scorer::init_with_input(scorer, input)
        .map(|(original, stream)| (original, TokenStreamEnum2::A(stream))),
    }
  }

  fn start_fragment(&mut self, fragment: &TextFragment<&str>) {
    match self {
      Self::Query(scorer) => scorer.start_fragment(fragment),
      Self::Term(scorer) => scorer.start_fragment(fragment),
    }
  }

  fn get_token_score(&mut self, attributes: &mut Attributes) -> Result<f32> {
    match self {
      Self::Query(scorer) => scorer.get_token_score(attributes),
      Self::Term(scorer) => scorer.get_token_score(attributes),
    }
  }

  fn get_fragment_score(&self) -> f32 {
    match self {
      Self::Query(scorer) => scorer.get_fragment_score(),
      Self::Term(scorer) => scorer.get_fragment_score(),
    }
  }

  fn set_max_doc_chars_to_analyze(&mut self, limit: i32) {
    if let Self::Query(scorer) = self {
      scorer.set_max_doc_chars_to_analyze(limit);
    }
  }
}

// The runner owns one fragmenter shared by all its Highlighters.
impl Fragmenter<RunnerScorer> for &mut SimpleFragmenter {
  fn start<TS: TokenStream + ?Sized>(&mut self, text: &str, stream: &mut TS) {
    <SimpleFragmenter as Fragmenter<RunnerScorer>>::start(self, text, stream);
  }

  fn is_new_fragment<A: TokenStreamAttributes + ?Sized>(
    &mut self,
    attributes: &A,
    scorer: &RunnerScorer,
  ) -> Result<bool> {
    <SimpleFragmenter as Fragmenter<RunnerScorer>>::is_new_fragment(self, attributes, scorer)
  }
}

const QUERY: i32 = 0;
const QUERY_TERM: i32 = 1;

struct TestHighlightRunner {
  mode: i32,
  frag: SimpleFragmenter,
}

impl TestHighlightRunner {
  fn new() -> Self {
    Self {
      mode: QUERY,
      frag: SimpleFragmenter::with_fragment_size(20),
    }
  }

  fn get_highlighter<F: Formatter>(
    &self,
    query: &Query,
    field_name: Option<&str>,
    formatter: F,
  ) -> Result<Highlighter<RunnerScorer, F>> {
    self.get_highlighter_with_expand_multi_term(query, field_name, formatter, true)
  }

  fn get_highlighter_with_expand_multi_term<F: Formatter>(
    &self,
    query: &Query,
    field_name: Option<&str>,
    formatter: F,
    expand_multi_term: bool,
  ) -> Result<Highlighter<RunnerScorer, F>> {
    let scorer = if self.mode == QUERY {
      let mut scorer = QueryScorer::with_field(query.clone(), field_name);
      if !expand_multi_term {
        scorer.set_expand_multi_term_query(false);
      }
      RunnerScorer::Query(Box::new(scorer))
    } else if self.mode == QUERY_TERM {
      RunnerScorer::Term(QueryTermScorer::new(query.clone())?)
    } else {
      return Err(LuceneError::illegal_state("Unknown highlight mode"));
    };
    Ok(Highlighter::with_formatter(formatter, scorer))
  }

  fn get_highlighter_with_terms<F: Formatter>(
    &self,
    weighted_terms: &[WeightedSpanTerm],
    formatter: F,
  ) -> Result<Highlighter<RunnerScorer, F>> {
    // The scorers own their terms. Keep the input array for the second setWeight call.
    if self.mode == QUERY {
      let terms = weighted_terms.iter().map(|term| {
        let mut copy = WeightedSpanTerm::with_position_sensitive(
          term.get_weight(),
          term.get_term(),
          term.is_position_sensitive(),
        );
        copy.add_position_spans(term.get_position_spans());
        copy
      });
      Ok(Highlighter::with_formatter(
        formatter,
        RunnerScorer::Query(Box::new(QueryScorer::from_weighted_terms(terms))),
      ))
    } else if self.mode == QUERY_TERM {
      let terms = weighted_terms
        .iter()
        .map(|term| WeightedTerm::new(term.get_weight(), term.get_term()));
      Ok(Highlighter::with_formatter(
        formatter,
        RunnerScorer::Term(QueryTermScorer::from_weighted_terms(terms)),
      ))
    } else {
      Err(LuceneError::illegal_state("Unknown highlight mode"))
    }
  }

  fn do_standard_highlights<A: Analyzer, F: Formatter + Copy>(
    &mut self,
    analyzer: &A,
    searcher: &DefaultIndexSearchCRShared,
    hits: &TopDocs<ScoreDoc>,
    query: &Query,
    formatter: F,
  ) -> Result<()> {
    self.do_standard_highlights_with_expand_mt(analyzer, searcher, hits, query, formatter, false)
  }

  fn do_standard_highlights_with_expand_mt<A: Analyzer, F: Formatter + Copy>(
    &mut self,
    analyzer: &A,
    searcher: &DefaultIndexSearchCRShared,
    hits: &TopDocs<ScoreDoc>,
    query: &Query,
    formatter: F,
    _expand_mt: bool,
  ) -> Result<()> {
    let mut term_vectors = searcher.get_index_reader().term_vectors()?;
    for score_doc in &hits.score_docs[..hits.total_hits.value()] {
      let doc_id = score_doc.doc;
      let doc = searcher.stored_fields()?.document(doc_id)?;
      let text = doc.get(FIELD_NAME)?.expect("stored text");
      let max_num_fragments_required = 2;
      let fragment_separator = "...";
      let mut token_stream = TokenSources::get_token_stream(
        FIELD_NAME,
        term_vectors.get(doc_id)?.as_ref(),
        &text,
        analyzer,
        -1,
      )?;
      let scorer = if self.mode == QUERY {
        RunnerScorer::Query(Box::new(QueryScorer::new(query.clone())))
      } else if self.mode == QUERY_TERM {
        RunnerScorer::Term(QueryTermScorer::new(query.clone())?)
      } else {
        return Err(LuceneError::illegal_argument(
          "'fragmentScorer' must not be null",
        ));
      };
      let highlighter = Highlighter::with_formatter(formatter, scorer);
      let mut highlighter = highlighter.set_text_fragmenter(&mut self.frag);
      let result = highlighter.get_best_fragments_with_separator(
        HighlighterInput::from_token_source(&mut token_stream),
        &text,
        max_num_fragments_required,
        fragment_separator,
      )?;
      if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
        println!("\t{result}");
      }
    }
    Ok(())
  }

  // Each anonymous run() implementation is supplied by its test.
  fn run<F: FnOnce(&mut Self) -> Result<()>>(&mut self, run: F) -> Result<()> {
    run(self)
  }

  fn start<F: FnMut(&mut Self) -> Result<()>>(&mut self, mut run: F) -> Result<()> {
    if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
      println!("Run QueryScorer");
    }
    self.run(&mut run)?;
    if std::env::var("tests.verbose").is_ok_and(|value| value == "true") {
      println!("Run QueryTermScorer");
    }
    self.mode = QUERY_TERM;
    self.run(run)
  }
}
