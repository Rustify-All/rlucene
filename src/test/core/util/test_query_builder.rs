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
use crate::core::analysis::dummy::dummy_analyzer::DummyAnalyzer;
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{
  AnalyzerTokenStreams, TokenStream, TokenStreamAttributes,
};
use crate::core::analysis::tokenizer::TokenizerBase;
use crate::core::index::BytesRef;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::boost_attribute_impl::BoostAttributeImpl;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::multi_phrase_query::MultiPhraseQuery;
use crate::core::search::phrase_query::{Builder as PhraseQueryBuilder, PhraseQuery};
use crate::core::search::synonym_query::Builder as SynonymQueryBuilder;
use crate::core::search::term_query::TermQuery;
use crate::core::util::attribute_source::{
  AttributeBinding, AttributeKey, AttributeSource, Attributes,
};
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::automation::reg_exp::RegExp;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::query_builder::QueryBuilder;
use crate::test_framework::core::analysis::canned_binary_token_stream::{
  BinaryToken, CannedBinaryTokenStream,
};
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::analysis::mock_synonym_analyzer::MockSynonymAnalyzer;
use crate::test_framework::core::analysis::mock_tokenizer::WHITESPACE;
use crate::test_framework::core::util::lucene_test_case::random;
use rand::Rng;

#[allow(dead_code)] // for quick search
struct TestQueryBuilder;

#[test]
fn test_term() -> Result<()> {
  let expected = TermQuery::new(Term::from_text("field", "test"));
  let builder = QueryBuilder::new(MockAnalyzer::new(&mut random()));
  assert_eq!(
    Some(expected.into()),
    builder.create_boolean_query("field", "test")?
  );
  Ok(())
}

#[test]
fn test_boolean() -> Result<()> {
  let mut expected = BooleanQueryBuilder::new();
  expected.add(
    TermQuery::new(Term::from_text("field", "foo")),
    Occur::Should,
  )?;
  expected.add(
    TermQuery::new(Term::from_text("field", "bar")),
    Occur::Should,
  )?;
  let builder = QueryBuilder::new(MockAnalyzer::new(&mut random()));
  assert_eq!(
    Some(expected.build().into()),
    builder.create_boolean_query("field", "foo bar")?
  );
  Ok(())
}

#[test]
fn test_boolean_must() -> Result<()> {
  let mut expected = BooleanQueryBuilder::new();
  expected.add(TermQuery::new(Term::from_text("field", "foo")), Occur::Must)?;
  expected.add(TermQuery::new(Term::from_text("field", "bar")), Occur::Must)?;
  let builder = QueryBuilder::new(MockAnalyzer::new(&mut random()));
  assert_eq!(
    Some(expected.build().into()),
    builder.create_boolean_query_with_operator("field", "foo bar", Occur::Must)?
  );
  Ok(())
}

#[test]
fn test_min_should_match_none() -> Result<()> {
  let builder = QueryBuilder::new(MockAnalyzer::new(&mut random()));
  assert_eq!(
    builder.create_boolean_query("field", "one two three four")?,
    builder.create_min_should_match_query("field", "one two three four", 0.0)?
  );
  Ok(())
}

#[test]
fn test_min_should_match_all() -> Result<()> {
  let builder = QueryBuilder::new(MockAnalyzer::new(&mut random()));
  assert_eq!(
    builder.create_boolean_query_with_operator("field", "one two three four", Occur::Must)?,
    builder.create_min_should_match_query("field", "one two three four", 1.0)?
  );
  Ok(())
}

#[test]
fn test_min_should_match() -> Result<()> {
  let mut expected_builder = BooleanQueryBuilder::new();
  expected_builder.add(
    TermQuery::new(Term::from_text("field", "one")),
    Occur::Should,
  )?;
  expected_builder.add(
    TermQuery::new(Term::from_text("field", "two")),
    Occur::Should,
  )?;
  expected_builder.add(
    TermQuery::new(Term::from_text("field", "three")),
    Occur::Should,
  )?;
  expected_builder.add(
    TermQuery::new(Term::from_text("field", "four")),
    Occur::Should,
  )?;

  let builder = QueryBuilder::new(MockAnalyzer::new(&mut random()));

  expected_builder.set_minimum_number_should_match(1);
  let expected = Some(expected_builder.clone().build().into());
  assert_eq!(
    expected,
    builder.create_min_should_match_query("field", "one two three four", 0.25)?
  );
  assert_eq!(
    expected,
    builder.create_min_should_match_query("field", "one two three four", 0.49)?
  );

  expected_builder.set_minimum_number_should_match(2);
  let expected = Some(expected_builder.clone().build().into());
  assert_eq!(
    expected,
    builder.create_min_should_match_query("field", "one two three four", 0.5)?
  );
  assert_eq!(
    expected,
    builder.create_min_should_match_query("field", "one two three four", 0.74)?
  );

  expected_builder.set_minimum_number_should_match(3);
  let expected = Some(expected_builder.build().into());
  assert_eq!(
    expected,
    builder.create_min_should_match_query("field", "one two three four", 0.75)?
  );
  assert_eq!(
    expected,
    builder.create_min_should_match_query("field", "one two three four", 0.99)?
  );
  Ok(())
}

#[test]
fn test_phrase_query_position_increments() -> Result<()> {
  let mut phrase_builder = PhraseQueryBuilder::new();
  phrase_builder.add(Term::from_text("field", "1"), 0)?;
  phrase_builder.add(Term::from_text("field", "2"), 2)?;
  let expected = phrase_builder.build()?;
  let stop_list =
    CharacterRunAutomaton::new(RegExp::from_string("[sS][tT][oO][pP]")?.to_automaton()?)?;

  let analyzer = MockAnalyzer::with_filter(&mut random(), WHITESPACE.clone(), false, stop_list);

  let builder = QueryBuilder::new(analyzer);
  assert_eq!(
    Some(expected.into()),
    builder.create_phrase_query("field", "1 stop 2")?
  );
  Ok(())
}

#[test]
fn test_empty() -> Result<()> {
  let builder = QueryBuilder::new(MockAnalyzer::new(&mut random()));
  assert!(builder.create_boolean_query("field", "")?.is_none());
  Ok(())
}

/// Simple synonyms test.
#[test]
fn test_synonyms() -> Result<()> {
  let mut expected = SynonymQueryBuilder::new("field");
  expected.add_term(Term::from_text("field", "dogs"))?;
  expected.add_term(Term::from_text("field", "dog"))?;
  let expected = Some(expected.build().into());
  let builder = QueryBuilder::new(MockSynonymAnalyzer::new(&mut random()));
  assert_eq!(expected, builder.create_boolean_query("field", "dogs")?);
  assert_eq!(expected, builder.create_phrase_query("field", "dogs")?);
  assert_eq!(
    expected,
    builder.create_boolean_query_with_operator("field", "dogs", Occur::Must)?
  );
  assert_eq!(expected, builder.create_phrase_query("field", "dogs")?);
  Ok(())
}

/// Forms a multi-phrase query.
#[test]
fn test_synonyms_phrase() -> Result<()> {
  let mut expected = MultiPhraseQuery::builder();
  expected.add_term(Term::from_text("field", "old"))?;
  expected.add_terms([
    Term::from_text("field", "dogs"),
    Term::from_text("field", "dog"),
  ])?;
  let builder = QueryBuilder::new(MockSynonymAnalyzer::new(&mut random()));
  assert_eq!(
    Some(expected.build().into()),
    builder.create_phrase_query("field", "old dogs")?
  );
  Ok(())
}

/// Forms a graph query.
#[test]
fn test_multi_word_synonyms_phrase() -> Result<()> {
  let mut expected = BooleanQueryBuilder::new();
  expected.add(
    PhraseQuery::from_terms_no_slop("field", ["guinea", "pig"])?,
    Occur::Should,
  )?;
  expected.add(
    TermQuery::new(Term::from_text("field", "cavy")),
    Occur::Should,
  )?;

  let builder = QueryBuilder::new(MockSynonymAnalyzer::new(&mut random()));
  assert_eq!(
    Some(expected.build().into()),
    builder.create_phrase_query("field", "guinea pig")?
  );
  Ok(())
}

#[test]
fn test_multi_word_synonyms_phrase_with_slop() -> Result<()> {
  let mut phrase = PhraseQueryBuilder::new();
  phrase.set_slop(4);
  phrase.add_term(Term::from_text("field", "guinea"))?;
  phrase.add_term(Term::from_text("field", "pig"))?;
  let mut expected = BooleanQueryBuilder::new();
  expected.add(phrase.build()?, Occur::Should)?;
  expected.add(
    TermQuery::new(Term::from_text("field", "cavy")),
    Occur::Should,
  )?;
  let builder = QueryBuilder::new(MockSynonymAnalyzer::new(&mut random()));
  assert_eq!(
    Some(expected.build().into()),
    builder.create_phrase_query_with_slop("field", "guinea pig", 4)?
  );
  Ok(())
}

/// Forms a graph query.
#[test]
fn test_multi_word_synonyms_boolean() -> Result<()> {
  for occur in [Occur::Should, Occur::Must] {
    let mut syn1 = BooleanQueryBuilder::new();
    syn1.add(
      TermQuery::new(Term::from_text("field", "guinea")),
      Occur::Must,
    )?;
    syn1.add(TermQuery::new(Term::from_text("field", "pig")), Occur::Must)?;
    let syn2 = TermQuery::new(Term::from_text("field", "cavy"));

    let mut synonym_query = BooleanQueryBuilder::new();
    synonym_query.add(syn1.build(), Occur::Should)?;
    synonym_query.add(syn2, Occur::Should)?;
    let synonym_query = synonym_query.build();

    let mut expected_graph_query = BooleanQueryBuilder::new();
    expected_graph_query.add(synonym_query.clone(), occur)?;

    let builder = QueryBuilder::new(MockSynonymAnalyzer::new(&mut random()));
    assert_eq!(
      Some(expected_graph_query.build().into()),
      builder.create_boolean_query_with_operator("field", "guinea pig", occur)?
    );

    let mut expected = BooleanQueryBuilder::new();
    expected.add(synonym_query.clone(), occur)?;
    expected.add(TermQuery::new(Term::from_text("field", "story")), occur)?;
    assert_eq!(
      Some(expected.build().into()),
      builder.create_boolean_query_with_operator("field", "guinea pig story", occur)?
    );

    let mut expected = BooleanQueryBuilder::new();
    expected.add(TermQuery::new(Term::from_text("field", "the")), occur)?;
    expected.add(synonym_query.clone(), occur)?;
    expected.add(TermQuery::new(Term::from_text("field", "story")), occur)?;
    assert_eq!(
      Some(expected.build().into()),
      builder.create_boolean_query_with_operator("field", "the guinea pig story", occur)?
    );

    let mut expected = BooleanQueryBuilder::new();
    expected.add(TermQuery::new(Term::from_text("field", "the")), occur)?;
    expected.add(synonym_query.clone(), occur)?;
    expected.add(TermQuery::new(Term::from_text("field", "story")), occur)?;
    expected.add(synonym_query, occur)?;
    assert_eq!(
      Some(expected.build().into()),
      builder.create_boolean_query_with_operator(
        "field",
        "the guinea pig story guinea pig",
        occur
      )?
    );
  }
  Ok(())
}

/// Forms a graph query.
#[test]
fn test_multi_word_phrase_synonyms_boolean() -> Result<()> {
  for occur in [Occur::Should, Occur::Must] {
    let syn1 = PhraseQuery::from_terms_no_slop("field", ["guinea", "pig"])?;
    let syn2 = TermQuery::new(Term::from_text("field", "cavy"));

    let mut synonym_query = BooleanQueryBuilder::new();
    synonym_query.add(syn1, Occur::Should)?;
    synonym_query.add(syn2, Occur::Should)?;
    let synonym_query = synonym_query.build();

    let mut expected_graph_query = BooleanQueryBuilder::new();
    expected_graph_query.add(synonym_query.clone(), occur)?;
    let mut builder = QueryBuilder::new(MockSynonymAnalyzer::new(&mut random()));
    builder.set_auto_generate_multi_term_synonyms_phrase_query(true);
    assert_eq!(
      Some(expected_graph_query.build().into()),
      builder.create_boolean_query_with_operator("field", "guinea pig", occur)?
    );

    let mut expected = BooleanQueryBuilder::new();
    expected.add(synonym_query.clone(), occur)?;
    expected.add(TermQuery::new(Term::from_text("field", "story")), occur)?;
    assert_eq!(
      Some(expected.build().into()),
      builder.create_boolean_query_with_operator("field", "guinea pig story", occur)?
    );

    let mut expected = BooleanQueryBuilder::new();
    expected.add(TermQuery::new(Term::from_text("field", "the")), occur)?;
    expected.add(synonym_query.clone(), occur)?;
    expected.add(TermQuery::new(Term::from_text("field", "story")), occur)?;
    assert_eq!(
      Some(expected.build().into()),
      builder.create_boolean_query_with_operator("field", "the guinea pig story", occur)?
    );

    let mut expected = BooleanQueryBuilder::new();
    expected.add(TermQuery::new(Term::from_text("field", "the")), occur)?;
    expected.add(synonym_query.clone(), occur)?;
    expected.add(TermQuery::new(Term::from_text("field", "story")), occur)?;
    expected.add(synonym_query, occur)?;
    assert_eq!(
      Some(expected.build().into()),
      builder.create_boolean_query_with_operator(
        "field",
        "the guinea pig story guinea pig",
        occur
      )?
    );
  }
  Ok(())
}

struct SimpleCjkTokenizer {
  base: TokenizerBase,
}

impl SimpleCjkTokenizer {
  fn new() -> Self {
    Self {
      base: TokenizerBase::new(Attributes::default()),
    }
  }
}

impl Closeable for SimpleCjkTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl TokenStream for SimpleCjkTokenizer {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    let mut ch = ['\0'];
    if self.base.input.read_buf(&mut ch)? < 0 {
      return Ok(false);
    }
    let attributes = self.get_attribute_source_mut();
    attributes.clear_attributes()?;
    attributes.set_empty()?.append_char(ch[0])?;
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

struct SimpleCjkAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl SimpleCjkAnalyzer {
  fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Analyzer for SimpleCjkAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let stream = AnalyzerTokenStreams::Custom(Box::new(SimpleCjkTokenizer::new()));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(SimpleCjkAnalyzer);

#[test]
fn test_cjk_term() -> Result<()> {
  // Individual CJK chars as terms.
  let analyzer = SimpleCjkAnalyzer::new();

  let mut expected = BooleanQueryBuilder::new();
  expected.add(
    TermQuery::new(Term::from_text("field", "中")),
    Occur::Should,
  )?;
  expected.add(
    TermQuery::new(Term::from_text("field", "国")),
    Occur::Should,
  )?;

  let builder = QueryBuilder::new(analyzer);
  assert_eq!(
    Some(expected.build().into()),
    builder.create_boolean_query("field", "中国")?
  );
  Ok(())
}

#[test]
fn test_cjk_phrase() -> Result<()> {
  // Individual CJK chars as terms.
  let analyzer = SimpleCjkAnalyzer::new();

  let expected = PhraseQuery::from_terms_no_slop("field", ["中", "国"])?;

  let builder = QueryBuilder::new(analyzer);
  assert_eq!(
    Some(expected.into()),
    builder.create_phrase_query("field", "中国")?
  );
  Ok(())
}

#[test]
fn test_cjk_sloppy_phrase() -> Result<()> {
  // Individual CJK chars as terms.
  let analyzer = SimpleCjkAnalyzer::new();

  let expected = PhraseQuery::from_terms(3, "field", ["中", "国"])?;

  let builder = QueryBuilder::new(analyzer);
  assert_eq!(
    Some(expected.into()),
    builder.create_phrase_query_with_slop("field", "中国", 3)?
  );
  Ok(())
}

/// Simple CJK synonym test.
/// Adds the synonym `國` for `国`.
struct MockCjkSynonymFilter<T> {
  base: TokenFilterBase<T>,
  add_synonym: bool,
}

impl<T: TokenStream<Attrs = Attributes>> MockCjkSynonymFilter<T> {
  fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm, AttributeKey::PositionIncrement]);
    Self {
      base: TokenFilterBase::new(input),
      add_synonym: false,
    }
  }
}

impl<T: TokenStream<Attrs = Attributes>> Closeable for MockCjkSynonymFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for MockCjkSynonymFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if self.add_synonym {
      // Inject the synonym.
      let attributes = self.get_attribute_source_mut();
      attributes.clear_attributes()?;
      attributes.set_empty()?.append_str(Some("國"))?;
      attributes.set_position_increment(0)?;
      self.add_synonym = false;
      return Ok(true);
    }

    if self.base.input.increment_token()? {
      let (length, buffer) = self.get_attribute_source().char_term_buffer()?;
      self.add_synonym = buffer[..length] == ['国'];
      Ok(true)
    } else {
      Ok(false)
    }
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for MockCjkSynonymFilter<T> {}

struct MockCjkSynonymAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl MockCjkSynonymAnalyzer {
  fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Analyzer for MockCjkSynonymAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = SimpleCjkTokenizer::new();
    let stream = AnalyzerTokenStreams::Custom(Box::new(MockCjkSynonymFilter::new(tokenizer)));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MockCjkSynonymAnalyzer);

/// Checks query construction for a CJK token with a synonym.
#[test]
fn test_cjk_synonym() -> Result<()> {
  let mut expected = SynonymQueryBuilder::new("field");
  expected.add_term(Term::from_text("field", "国"))?;
  expected.add_term(Term::from_text("field", "國"))?;
  let expected = Some(expected.build().into());
  let builder = QueryBuilder::new(MockCjkSynonymAnalyzer::new());
  assert_eq!(expected, builder.create_boolean_query("field", "国")?);
  assert_eq!(expected, builder.create_phrase_query("field", "国")?);
  assert_eq!(
    expected,
    builder.create_boolean_query_with_operator("field", "国", Occur::Must)?
  );
  Ok(())
}

/// Synonyms with the default OR operator.
#[test]
fn test_cjk_synonyms_or() -> Result<()> {
  let mut expected = BooleanQueryBuilder::new();
  expected.add(
    TermQuery::new(Term::from_text("field", "中")),
    Occur::Should,
  )?;
  let mut inner = SynonymQueryBuilder::new("field");
  inner.add_term(Term::from_text("field", "国"))?;
  inner.add_term(Term::from_text("field", "國"))?;
  expected.add(inner.build(), Occur::Should)?;
  let builder = QueryBuilder::new(MockCjkSynonymAnalyzer::new());
  assert_eq!(
    Some(expected.build().into()),
    builder.create_boolean_query("field", "中国")?
  );
  Ok(())
}

/// More complex synonyms with the default OR operator.
#[test]
fn test_cjk_synonyms_or2() -> Result<()> {
  let mut expected = BooleanQueryBuilder::new();
  expected.add(
    TermQuery::new(Term::from_text("field", "中")),
    Occur::Should,
  )?;
  let mut inner = SynonymQueryBuilder::new("field");
  inner.add_term(Term::from_text("field", "国"))?;
  inner.add_term(Term::from_text("field", "國"))?;
  let inner = inner.build();
  expected.add(inner.clone(), Occur::Should)?;
  expected.add(inner, Occur::Should)?;
  let builder = QueryBuilder::new(MockCjkSynonymAnalyzer::new());
  assert_eq!(
    Some(expected.build().into()),
    builder.create_boolean_query("field", "中国国")?
  );
  Ok(())
}

/// Synonyms with the default AND operator.
#[test]
fn test_cjk_synonyms_and() -> Result<()> {
  let mut expected = BooleanQueryBuilder::new();
  expected.add(TermQuery::new(Term::from_text("field", "中")), Occur::Must)?;
  let mut inner = SynonymQueryBuilder::new("field");
  inner.add_term(Term::from_text("field", "国"))?;
  inner.add_term(Term::from_text("field", "國"))?;
  expected.add(inner.build(), Occur::Must)?;
  let builder = QueryBuilder::new(MockCjkSynonymAnalyzer::new());
  assert_eq!(
    Some(expected.build().into()),
    builder.create_boolean_query_with_operator("field", "中国", Occur::Must)?
  );
  Ok(())
}

/// More complex synonyms with the default AND operator.
#[test]
fn test_cjk_synonyms_and2() -> Result<()> {
  let mut expected = BooleanQueryBuilder::new();
  expected.add(TermQuery::new(Term::from_text("field", "中")), Occur::Must)?;
  let mut inner = SynonymQueryBuilder::new("field");
  inner.add_term(Term::from_text("field", "国"))?;
  inner.add_term(Term::from_text("field", "國"))?;
  let inner = inner.build();
  expected.add(inner.clone(), Occur::Must)?;
  expected.add(inner, Occur::Must)?;
  let builder = QueryBuilder::new(MockCjkSynonymAnalyzer::new());
  assert_eq!(
    Some(expected.build().into()),
    builder.create_boolean_query_with_operator("field", "中国国", Occur::Must)?
  );
  Ok(())
}

/// Forms a multi-phrase query.
#[test]
fn test_cjk_synonyms_phrase() -> Result<()> {
  let mut expected = MultiPhraseQuery::builder();
  expected.add_term(Term::from_text("field", "中"))?;
  expected.add_terms([
    Term::from_text("field", "国"),
    Term::from_text("field", "國"),
  ])?;
  let builder = QueryBuilder::new(MockCjkSynonymAnalyzer::new());
  assert_eq!(
    Some(expected.clone().build().into()),
    builder.create_phrase_query("field", "中国")?
  );
  expected.set_slop(3)?;
  assert_eq!(
    Some(expected.build().into()),
    builder.create_phrase_query_with_slop("field", "中国", 3)?
  );
  Ok(())
}

struct NoTermAnalyzer {
  stored_value: AnalyzerStoredValue,
}

impl NoTermAnalyzer {
  fn new() -> Self {
    Self {
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Analyzer for NoTermAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = NoTermTokenizer {
      base: TokenizerBase::new(Attributes::new()),
      was_reset: false,
    };
    let stream = AnalyzerTokenStreams::Custom(Box::new(tokenizer));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(NoTermAnalyzer);

struct NoTermTokenizer {
  base: TokenizerBase,
  was_reset: bool,
}

impl Closeable for NoTermTokenizer {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl TokenStream for NoTermTokenizer {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    assert!(self.was_reset);
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    assert!(!self.was_reset);
    self.was_reset = true;
    Ok(())
  }

  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

#[test]
fn test_no_term_attribute() -> Result<()> {
  // Use a tokenizer without the term attribute that MockTokenizer registers.
  let builder = QueryBuilder::new(NoTermAnalyzer::new());
  assert!(builder.create_boolean_query("field", "whatever")?.is_none());

  // Check that reusing the tokenizer still exposes no term attribute.
  let mut stream = builder
    .get_analyzer()
    .token_stream_from_text("field", "whatever".into())?;
  let has_term = stream
    .get_attribute_source()
    .has_attribute(AttributeKey::TermToBytesRef);
  stream.close()?;
  assert!(!has_term);
  Ok(())
}

#[test]
fn test_max_boolean_clause() -> Result<()> {
  let new_stream = || {
    let size = 34;
    let mut tokens = Vec::with_capacity(size);
    let term1 = BytesRef::from_string("ff");
    let term2 = BytesRef::from_string("f");
    let mut i = 0_usize;
    while i < size {
      tokens.push(BinaryToken::with_pos_inc_pos_len(term2.clone(), 1, 1));
      if i.is_multiple_of(2) {
        tokens.push(BinaryToken::with_pos_inc_pos_len(term1.clone(), 0, 2));
        i += 2;
      } else {
        i += 1;
      }
    }
    CannedBinaryTokenStream::new(tokens)
  };

  let builder = QueryBuilder::new(DummyAnalyzer::new());
  for occur in [Occur::Must, Occur::Should] {
    let mut stream = new_stream()?;
    let result = builder.analyze_graph_boolean("", &mut stream, occur);
    stream.close()?;
    assert!(matches!(
      result.as_ref().map_err(LuceneError::kind),
      Err(LuceneErrorKind::TooManyClauses(_))
    ));
  }
  let mut stream = new_stream()?;
  let result = builder.analyze_graph_phrase(&mut stream, "", 0);
  stream.close()?;
  assert!(matches!(
    result.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::TooManyClauses(_))
  ));
  Ok(())
}

struct MockBoostTokenFilter<T> {
  base: TokenFilterBase<T>,
}

impl<T: TokenStream<Attrs = Attributes>> MockBoostTokenFilter<T> {
  fn new(mut input: T) -> Self {
    let attributes = input.get_attribute_source_mut();
    attributes.add_attribute_impl(BoostAttributeImpl::new(), [AttributeBinding::boost()]);
    attributes.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}

impl<T: TokenStream<Attrs = Attributes>> Closeable for MockBoostTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for MockBoostTokenFilter<T> {
  type Attrs = Attributes;

  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let attributes = self.get_attribute_source_mut();
    if attributes.length()? == 3 {
      attributes.set_boost(0.5)?;
    }
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }

  fn get_attribute_source(&self) -> &Attributes {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Attributes {
    self.base.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for MockBoostTokenFilter<T> {}

struct MockBoostAnalyzer {
  wrapped: MockSynonymAnalyzer,
  stored_value: AnalyzerStoredValue,
}

impl MockBoostAnalyzer {
  fn new<R: Rng + ?Sized>(random: &mut R) -> Self {
    Self {
      wrapped: MockSynonymAnalyzer::new(random),
      stored_value: AnalyzerStoredValue::new(),
    }
  }
}

impl Analyzer for MockBoostAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let sink = MockBoostTokenFilter::new(self.wrapped.synonym_stream());
    let stream = AnalyzerTokenStreams::Custom(Box::new(sink));
    Ok(TokenStreamComponents::new(stream, None))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

crate::impl_analyzer_close!(MockBoostAnalyzer);

#[test]
fn test_token_stream_boosts() -> Result<()> {
  let builder = QueryBuilder::new(MockBoostAnalyzer::new(&mut random()));
  let query = builder.create_boolean_query("field", "hot dogs")?;
  let mut synonyms = SynonymQueryBuilder::new("field");
  synonyms.add_term(Term::from_text("field", "dogs"))?;
  synonyms.add_term_with_boost(Term::from_text("field", "dog"), 0.5)?;
  let mut expected = BooleanQueryBuilder::new();
  expected.add(
    BoostQuery::new(TermQuery::new(Term::from_text("field", "hot")), 0.5)?,
    Occur::Should,
  )?;
  expected.add(synonyms.build(), Occur::Should)?;

  assert_eq!(Some(expected.build().into()), query);
  Ok(())
}
