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
use crate::analysis::common::analysis_impl::core::keyword_tokenizer::KeywordTokenizer;
use crate::analysis::common::analysis_impl::en::english_analyzer::ENGLISH_STOP_WORDS_SET;
use crate::analysis::common::analysis_impl::miscellaneous::keyword_marker_filter::KeywordMarkerFilter;
use crate::analysis::common::analysis_impl::miscellaneous::word_delimiter_graph_filter::*;
use crate::analysis::common::analysis_impl::miscellaneous::word_delimiter_iterator::DEFAULT_WORD_DELIM_TABLE;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::character::Character;
use crate::core::analysis::filtering_token_filter::delegate_filtering_token_filter;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to5, assert_analyzes_to6, assert_token_stream_contents1,
  assert_token_stream_contents12, check_analysis_consistency1, check_random_data_with_options,
};
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to8, assert_graph_strings, assert_graph_strings_stream,
  check_analysis_consistency2, get_graph_strings,
};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, MockTokenizer, WHITESPACE};
use crate::test_framework::core::analysis::token::with_range;
use crate::test_framework::core::util::lucene_test_case::{at_least, random, random_multiplier};
use rand::RngExt;
use std::collections::HashSet;
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestWordDelimiterGraphFilter;

struct WdfAnalyzer {
  stored_value: AnalyzerStoredValue,
  build: Box<dyn Fn() -> Result<TokenStreamComponents> + Send + Sync>,
}
impl WdfAnalyzer {
  fn new<F: Fn() -> Result<TokenStreamComponents> + Send + Sync + 'static>(build: F) -> Self {
    Self {
      stored_value: AnalyzerStoredValue::new(),
      build: Box::new(build),
    }
  }
}
impl Analyzer for WdfAnalyzer {
  fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
    (self.build)()
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
impl Closeable for WdfAnalyzer {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
fn components<T: TokenStream<Attrs = Attributes> + Send + Sync + 'static>(
  ts: T,
) -> TokenStreamComponents {
  let stream: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(ts);
  TokenStreamComponents::new(stream, None)
}
// The longer path through "foo" and "bar" shares its starting position with "foobar". The
// concatenation covers both parts and the intervening delimiter.
#[test]
fn test_offsets() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;

  let mut wdf = WordDelimiterGraphFilter::with_options(
    CannedTokenStream::new(vec![with_range(Some("foo-bar"), 5, 12)?]),
    true,
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  )?;
  assert_token_stream_contents1(
    &mut wdf,
    &["foobar", "foo", "bar"],
    Some(&[5, 5, 9]),
    Some(&[12, 8, 12]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )?;

  // The input span is too short for subword offsets. Every path inherits both original offsets.
  let mut wdf = WordDelimiterGraphFilter::with_options(
    CannedTokenStream::new(vec![with_range(Some("foo-bar"), 5, 6)?]),
    true,
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  )?;
  assert_token_stream_contents1(
    &mut wdf,
    &["foobar", "foo", "bar"],
    Some(&[5, 5, 5]),
    Some(&[6, 6, 6]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )?;
  Ok(())
}
// A trailing delimiter shortens the end offset of the single remaining part.
#[test]
fn test_offset_change() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;

  let mut wdf = WordDelimiterGraphFilter::with_options(
    CannedTokenStream::new(vec![with_range(Some("übelkeit)"), 7, 16)?]),
    true,
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  )?;
  assert_token_stream_contents1(
    &mut wdf,
    &["übelkeit"],
    Some(&[7]),
    Some(&[15]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )?;
  Ok(())
}
// The input span is longer than the token text, so both original offsets must survive even after
// stripping the opening parenthesis.
#[test]
fn test_offset_change2() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;

  let mut wdf = WordDelimiterGraphFilter::with_options(
    CannedTokenStream::new(vec![with_range(Some("(übelkeit"), 7, 17)?]),
    true,
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  )?;
  assert_token_stream_contents1(
    &mut wdf,
    &["übelkeit"],
    Some(&[7]),
    Some(&[17]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )?;
  Ok(())
}
// With a matching input span, skipping the opening parenthesis advances the start by one.
#[test]
fn test_offset_change3() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;

  let mut wdf = WordDelimiterGraphFilter::with_options(
    CannedTokenStream::new(vec![with_range(Some("(übelkeit"), 7, 16)?]),
    true,
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  )?;
  assert_token_stream_contents1(
    &mut wdf,
    &["übelkeit"],
    Some(&[8]),
    Some(&[16]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )?;
  Ok(())
}
// Exclude both outer delimiters from the offsets of the joined term.
#[test]
fn test_offset_change4() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;

  let mut wdf = WordDelimiterGraphFilter::with_options(
    CannedTokenStream::new(vec![with_range(Some("(foo,bar)"), 7, 16)?]),
    true,
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  )?;
  assert_token_stream_contents1(
    &mut wdf,
    &["foobar", "foo", "bar"],
    Some(&[8, 8, 12]),
    Some(&[15, 11, 15]),
    None,
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )?;
  Ok(())
}

fn do_split(input: &str, output: &[&str]) -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader(input.into())?;
  let mut wdf = WordDelimiterGraphFilter::with_options(
    tokenizer,
    false,
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  )?;
  assert_token_stream_contents12(&mut wdf, output)
}
#[test]
fn test_splits() -> Result<()> {
  do_split("basic-split", &["basic", "split"])?;
  do_split("camelCase", &["camel", "Case"])?;
  // The Thai tone mark belongs to the surrounding word.
  do_split("บ้าน", &["บ้าน"])?;
  // Strip the possessive even when another delimiter follows it.
  do_split("test's'", &["test"])?;
  // In Cyrillic, an initial capital stays with the word. A lowercase-to-uppercase transition
  // starts a new part.
  do_split("Роберт", &["Роберт"])?;
  do_split("РобЕрт", &["Роб", "Ерт"])?;
  // Titlecase and modifier letters, enclosing marks and combining marks all stay within their
  // words.
  do_split("aǅungla", &["aǅungla"])?;
  do_split("ســـــــــــــــــلام", &["ســـــــــــــــــلام"])?;
  do_split("test⃝", &["test⃝"])?;
  do_split("हिन्दी", &["हिन्दी"])?;
  // Arabic-Indic digits form a single number.
  do_split("١٢٣٤", &["١٢٣٤"])?;
  // Keep both supplementary characters intact in the same part.
  do_split("𠀀𠀀", &["𠀀𠀀"])?;
  Ok(())
}

fn do_split_possessive(stem_possessive: i32, input: &str, output: &[&str]) -> Result<()> {
  let mut flags =
    GENERATE_WORD_PARTS | GENERATE_NUMBER_PARTS | SPLIT_ON_CASE_CHANGE | SPLIT_ON_NUMERICS;
  if stem_possessive == 1 {
    flags |= STEM_ENGLISH_POSSESSIVE;
  }
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), KEYWORD.clone(), false);
  tokenizer.set_reader(input.into())?;
  let mut wdf = WordDelimiterGraphFilter::new(tokenizer, flags, None)?;
  assert_token_stream_contents12(&mut wdf, output)
}
// Disabling possessive stemming makes the apostrophe an ordinary delimiter, leaving "s" as a
// separate part.
#[test]
fn test_possessives() -> Result<()> {
  do_split_possessive(1, "ra's", &["ra"])?;
  do_split_possessive(0, "ra's", &["ra", "s"])
}
// The joined term and both parts inherit the original token type.
#[test]
fn test_token_type() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;
  let mut token = with_range(Some("foo-bar"), 5, 12)?;
  token.set_type("mytype")?;
  let mut wdf = WordDelimiterGraphFilter::new(CannedTokenStream::new(vec![token]), flags, None)?;
  assert_token_stream_contents1(
    &mut wdf,
    &["foobar", "foo", "bar"],
    None,
    None,
    Some(&["mytype", "mytype", "mytype"]),
    None,
    None,
    None,
    None,
    None,
    false,
    None,
    None,
  )
}
// Give both "largegap" and "/" an increment of ten so the tests can distinguish a retained token
// from a discarded delimiter.
struct LargePosIncTokenFilter<T> {
  base: TokenFilterBase<T>,
}
impl<T: TokenStream> LargePosIncTokenFilter<T> {
  fn new(input: T) -> Self {
    Self {
      base: TokenFilterBase::new(input),
    }
  }
}
impl<T: TokenStream> TokenStream for LargePosIncTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if !self.base.input.increment_token()? {
      return Ok(false);
    }
    let att = self.base.get_attribute_source_mut();
    let (length, term) = att.char_term_buffer()?;
    let text = &term[..length];
    if text.iter().copied().eq("largegap".chars()) || text == ['/'] {
      att.set_position_increment(10)?;
    }
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }
  fn reset(&mut self) -> Result<()> {
    self.base.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for LargePosIncTokenFilter<T> {}
impl<T: TokenStream> Closeable for LargePosIncTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
#[test]
fn test_position_increments() -> Result<()> {
  let mut a4 = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterGraphFilter::new(
      tokenizer,
      SPLIT_ON_NUMERICS
        | GENERATE_WORD_PARTS
        | PRESERVE_ORIGINAL
        | GENERATE_NUMBER_PARTS
        | SPLIT_ON_CASE_CHANGE,
      Some(Arc::new(CharArraySet::empty_set())),
    )?))
  });
  // Preserving originals also keeps the standalone hyphen at its own position.
  assert_analyzes_to8(
    &mut random(),
    &a4,
    "SAL_S8371 - SAL",
    &["SAL_S8371", "SAL", "S", "8371", "-", "SAL"],
    Some(&[1, 0, 1, 1, 1, 1]),
  )?;
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;
  let mut prot_words = CharArraySet::new(false);
  prot_words.add_str("NUTCH");
  let prot_words = Arc::new(prot_words);
  let protected = prot_words.clone();
  let mut a = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterGraphFilter::with_options(
      tokenizer,
      true,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      Some(protected.clone()),
    )?))
  });
  // The slash disappears, but its increment carries over to the next position, including before a
  // split or protected term.
  assert_analyzes_to5(
    &mut random(),
    &a,
    "LUCENE / SOLR",
    &["LUCENE", "SOLR"],
    Some(&[0, 9]),
    Some(&[6, 13]),
    None,
    Some(&[1, 2]),
    None,
    false,
    None,
  )?;
  assert_analyzes_to5(
    &mut random(),
    &a,
    "LUCENE / solR",
    &["LUCENE", "solR", "sol", "R"],
    Some(&[0, 9, 9, 12]),
    Some(&[6, 13, 12, 13]),
    None,
    Some(&[1, 2, 0, 1]),
    None,
    false,
    None,
  )?;
  assert_analyzes_to5(
    &mut random(),
    &a,
    "LUCENE / NUTCH SOLR",
    &["LUCENE", "NUTCH", "SOLR"],
    Some(&[0, 9, 15]),
    Some(&[6, 14, 19]),
    None,
    Some(&[1, 2, 1]),
    None,
    false,
    None,
  )?;
  let protected = prot_words.clone();
  let mut a2 = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterGraphFilter::with_options(
      LargePosIncTokenFilter::new(tokenizer),
      true,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      Some(protected.clone()),
    )?))
  });
  // The unsplit term keeps its own increment of ten.
  assert_analyzes_to5(
    &mut random(),
    &a2,
    "LUCENE largegap SOLR",
    &["LUCENE", "largegap", "SOLR"],
    Some(&[0, 7, 16]),
    Some(&[6, 15, 20]),
    None,
    Some(&[1, 10, 1]),
    None,
    false,
    None,
  )?;
  // The discarded slash contributes ten positions to the next token, including when that token is
  // split or protected.
  assert_analyzes_to5(
    &mut random(),
    &a2,
    "LUCENE / SOLR",
    &["LUCENE", "SOLR"],
    Some(&[0, 9]),
    Some(&[6, 13]),
    None,
    Some(&[1, 11]),
    None,
    false,
    None,
  )?;
  assert_analyzes_to5(
    &mut random(),
    &a2,
    "LUCENE / solR",
    &["LUCENE", "solR", "sol", "R"],
    Some(&[0, 9, 9, 12]),
    Some(&[6, 13, 12, 13]),
    None,
    Some(&[1, 11, 0, 1]),
    None,
    false,
    None,
  )?;
  assert_analyzes_to5(
    &mut random(),
    &a2,
    "LUCENE / NUTCH SOLR",
    &["LUCENE", "NUTCH", "SOLR"],
    Some(&[0, 9, 15]),
    Some(&[6, 14, 19]),
    None,
    Some(&[1, 11, 1]),
    None,
    false,
    None,
  )?;
  let mut a3 = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let filter = StopFilter::new(tokenizer, ENGLISH_STOP_WORDS_SET.clone());
    Ok(components(WordDelimiterGraphFilter::with_options(
      filter,
      true,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      Some(prot_words.clone()),
    )?))
  });
  assert_analyzes_to5(
    &mut random(),
    &a3,
    "lucene.solr",
    &["lucenesolr", "lucene", "solr"],
    Some(&[0, 0, 7]),
    Some(&[11, 6, 11]),
    None,
    Some(&[1, 0, 1]),
    None,
    false,
    None,
  )?;
  // Removing the leading stop word advances the first output by two. The alternative at that
  // position still has increment zero.
  assert_analyzes_to5(
    &mut random(),
    &a3,
    "the lucene.solr",
    &["lucenesolr", "lucene", "solr"],
    Some(&[4, 4, 11]),
    Some(&[15, 10, 15]),
    None,
    Some(&[2, 0, 1]),
    None,
    false,
    None,
  )?;
  IOUtils::close([&mut a, &mut a2, &mut a3, &mut a4])
}
// The marker protects terms starting with "k" only when the delimiter filter honors
// IGNORE_KEYWORDS.
#[test]
fn test_keyword_filter() -> Result<()> {
  assert_analyzes_to6(
    &mut random(),
    &keyword_test_analyzer(GENERATE_WORD_PARTS),
    "abc-def klm-nop kpop",
    &["abc", "def", "klm", "nop", "kpop"],
  )?;
  assert_analyzes_to5(
    &mut random(),
    &keyword_test_analyzer(GENERATE_WORD_PARTS | IGNORE_KEYWORDS),
    "abc-def klm-nop kpop",
    &["abc", "def", "klm-nop", "kpop"],
    Some(&[0, 0, 8, 16]),
    Some(&[7, 7, 15, 20]),
    None,
    Some(&[1, 1, 1, 1]),
    None,
    false,
    None,
  )?;
  Ok(())
}

fn keyword_test_analyzer(flags: i32) -> WdfAnalyzer {
  struct StartsWithK<T> {
    base: KeywordMarkerFilter<T>,
  }

  impl<T: TokenStream> StartsWithK<T> {
    fn is_keyword(att: &T::Attrs) -> Result<bool> {
      // Marks terms starting with the letter 'k' as keywords.
      let (length, term) = att.char_term_buffer()?;
      Ok(term[..length].first() == Some(&'k'))
    }
  }

  impl<T: TokenStream> TokenStream for StartsWithK<T> {
    type Attrs = T::Attrs;

    fn increment_token(&mut self) -> Result<bool> {
      self.base.increment_token(Self::is_keyword)
    }

    delegate_filtering_token_filter!(base);
  }

  impl<T: TokenStream> TokenFilter for StartsWithK<T> {}

  impl<T: TokenStream> Closeable for StartsWithK<T> {
    fn close(&mut self) -> Result<()> {
      self.base.close()
    }
  }

  WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    let mut base = KeywordMarkerFilter::new(tokenizer);
    base
      .input_mut()
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    let k_filter = StartsWithK { base };
    Ok(components(WordDelimiterGraphFilter::new(
      k_filter, flags, None,
    )?))
  })
}
// The original precedes the concatenation, even when their text is identical.
#[test]
fn test_original_token_emitted_first() -> Result<()> {
  let flags = PRESERVE_ORIGINAL
    | GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_WORDS
    | CATENATE_NUMBERS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;
  let mut a = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterGraphFilter::with_options(
      tokenizer,
      true,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      None,
    )?))
  });
  assert_analyzes_to6(
    &mut random(),
    &a,
    "abc-def abcDEF abc123",
    &[
      "abc-def", "abcdef", "abc", "def", "abcDEF", "abcDEF", "abc", "DEF", "abc123", "abc123",
      "abc", "123",
    ],
  )?;
  a.close()
}
// LUCENE-9006. Suppress individual number parts while preserving the original and joining all
// parts. Emission order must keep start offsets from moving backwards.
#[test]
fn test_catenate_all_emitted_before_parts() -> Result<()> {
  let flags = PRESERVE_ORIGINAL | GENERATE_WORD_PARTS | CATENATE_ALL;
  let use_char_filter = true;
  let graph_offsets_are_correct = false;
  // Enable internal offset adjustment here so the assertions can distinguish the word part from
  // the two full-span alternatives.
  let mut a = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterGraphFilter::with_options(
      tokenizer,
      true,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      None,
    )?))
  });
  {
    // The leading digit contributes to the concatenation even though it has no token of its own.
    // Both full-span terms must precede the word that starts at offset two.
    let mut ts = a.token_stream("dummy", "8-other".into())?;
    assert_token_stream_contents1(
      &mut *ts,
      &["8-other", "8other", "other"],
      Some(&[0, 0, 2]),
      Some(&[7, 7, 7]),
      None,
      Some(&[1, 0, 0]),
      None,
      None,
      None,
      None,
      false,
      None,
      None,
    )?;
  }
  check_analysis_consistency2(
    &mut random(),
    &a,
    use_char_filter,
    "8-other",
    graph_offsets_are_correct,
  )?;
  // Also compare complete paths with the default analyzer, which leaves the input offsets intact.
  verify("8-other", flags)?;
  {
    // A trailing digit extends the concatenation beyond the end offset of the word part.
    let mut ts = a.token_stream("dummy", "other-9".into())?;
    assert_token_stream_contents1(
      &mut *ts,
      &["other-9", "other9", "other"],
      Some(&[0, 0, 0]),
      Some(&[7, 7, 5]),
      None,
      Some(&[1, 0, 0]),
      None,
      None,
      None,
      None,
      false,
      None,
      None,
    )?;
  }
  check_analysis_consistency2(
    &mut random(),
    &a,
    use_char_filter,
    "other-9",
    graph_offsets_are_correct,
  )?;
  verify("9-other", flags)?;
  a.close()
}
// At each start position the longest concatenation comes first, followed by shorter alternatives.
#[test]
fn test_lots_of_concatenating() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_WORDS
    | CATENATE_NUMBERS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;
  let mut a = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterGraphFilter::with_options(
      tokenizer,
      true,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      None,
    )?))
  });
  assert_analyzes_to5(
    &mut random(),
    &a,
    "abc-def-123-456",
    &[
      "abcdef123456",
      "abcdef",
      "abc",
      "def",
      "123456",
      "123",
      "456",
    ],
    Some(&[0, 0, 0, 4, 8, 8, 12]),
    Some(&[15, 7, 3, 7, 15, 11, 15]),
    None,
    Some(&[1, 0, 0, 1, 1, 0, 1]),
    None,
    false,
    None,
  )?;
  a.close()
}
// The original comes first. With internal offset adjustment disabled, every alternative inherits
// the entire input span.
#[test]
fn test_lots_of_concatenating2() -> Result<()> {
  let flags = PRESERVE_ORIGINAL
    | GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_WORDS
    | CATENATE_NUMBERS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;
  let mut a = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterGraphFilter::new(
      tokenizer, flags, None,
    )?))
  });
  assert_analyzes_to5(
    &mut random(),
    &a,
    "abc-def-123-456",
    &[
      "abc-def-123-456",
      "abcdef123456",
      "abcdef",
      "abc",
      "def",
      "123456",
      "123",
      "456",
    ],
    Some(&[0, 0, 0, 0, 0, 0, 0, 0]),
    Some(&[15, 15, 15, 15, 15, 15, 15, 15]),
    None,
    Some(&[1, 0, 0, 0, 1, 1, 0, 1]),
    None,
    false,
    None,
  )?;
  a.close()
}
// Vary the split and concatenation flags and the protected set. The consistency checks here do
// not require matching offsets at shared graph positions.
#[test]
fn test_random_strings() -> Result<()> {
  let mut rng = random();
  let num_iterations = at_least(&mut rng, 3);
  for _ in 0..num_iterations {
    let flags = rng.random_range(0..512);
    let protected_words = if rng.random::<bool>() {
      let mut set = CharArraySet::new(false);
      set.add_all(["a", "b", "cd"]);
      Some(Arc::new(set))
    } else {
      None
    };
    let a = Arc::new(WdfAnalyzer::new(move || {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      Ok(components(WordDelimiterGraphFilter::new(
        tokenizer,
        flags,
        protected_words.clone(),
      )?))
    }));
    check_random_data_with_options(&mut rng, &a, 100 * random_multiplier(), 20, false, false)?;
    Arc::into_inner(a).expect("released analyzer").close()?;
  }
  Ok(())
}
// Raise the input length limit to 8192 to exercise buffering on long random text.
#[test]
fn test_random_huge_strings() -> Result<()> {
  let mut rng = random();
  let num_iterations = at_least(&mut rng, 1);
  for _ in 0..num_iterations {
    let flags = rng.random_range(0..512);
    let protected_words = if rng.random::<bool>() {
      let mut set = CharArraySet::new(false);
      set.add_all(["a", "b", "cd"]);
      Some(Arc::new(set))
    } else {
      None
    };
    let a = Arc::new(WdfAnalyzer::new(move || {
      let tokenizer =
        MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
      Ok(components(WordDelimiterGraphFilter::new(
        tokenizer,
        flags,
        protected_words.clone(),
      )?))
    }));
    check_random_data_with_options(&mut rng, &a, 10 * random_multiplier(), 8192, false, false)?;
    Arc::into_inner(a).expect("released analyzer").close()?;
  }
  Ok(())
}
// The flags determine whether the empty term survives. Check consistency for each combination
// without assuming a fixed token count.
#[test]
fn test_empty_term() -> Result<()> {
  let mut rng = random();
  for flags in 0..512 {
    let protected_words = if rng.random::<bool>() {
      let mut set = CharArraySet::new(false);
      set.add_all(["a", "b", "cd"]);
      Some(Arc::new(set))
    } else {
      None
    };
    let mut a = WdfAnalyzer::new(move || {
      let tokenizer = KeywordTokenizer::new()?;
      Ok(components(WordDelimiterGraphFilter::new(
        tokenizer,
        flags,
        protected_words.clone(),
      )?))
    });
    let use_char_filter = rng.random();
    check_analysis_consistency1(&mut rng, &a, use_char_filter, "")?;
    a.close()?;
  }
  Ok(())
}

fn get_analyzer(flags: i32) -> WdfAnalyzer {
  get_analyzer_with_protected_words(flags, None)
}
fn get_analyzer_with_protected_words(
  flags: i32,
  protected_words: Option<Arc<CharArraySet>>,
) -> WdfAnalyzer {
  WdfAnalyzer::new(move || {
    let tokenizer = KeywordTokenizer::new()?;
    Ok(components(WordDelimiterGraphFilter::new(
      tokenizer,
      flags,
      protected_words.clone(),
    )?))
  })
}
fn has(flags: i32, flag: i32) -> bool {
  flags & flag != 0
}
// A part of the reference split, with a half-open range of character indices and the type of its
// first character.
struct WordPart {
  part: String,
  start_offset: usize,
  end_offset: usize,
  ty: i32,
}
impl WordPart {
  fn new(text: &[char], start_offset: usize, end_offset: usize) -> Self {
    let part = text[start_offset..end_offset].iter().collect();
    Self {
      part,
      start_offset,
      end_offset,
      ty: to_type(text[start_offset]),
    }
  }
}
impl Display for WordPart {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "WordPart({} {}-{})",
      self.part, self.start_offset, self.end_offset
    )
  }
}
const NUMBER: i32 = 0;
const LETTER: i32 = 1;
const DELIM: i32 = 2;
fn to_type(ch: char) -> i32 {
  if Character::is_digit(ch) {
    NUMBER
  } else if Character::is_letter(ch) {
    LETTER
  } else {
    DELIM
  }
}
// Build the expected set of graph paths directly from the input and flags, independently of the
// production iterator. Spaces separate successive tokens on a path.
fn slow_wdf(text: &str, flags: i32) -> HashSet<String> {
  let chars: Vec<_> = text.chars().collect();
  let mut word_parts = Vec::new();
  let mut last_ch = '\0';
  let mut word_part_start = 0;
  let mut in_token = false;
  let mut i = 0;
  // First find the parts, deferring all decisions about which paths to emit.
  while i < chars.len() {
    let ch = chars[i];
    // A delimiter closes the current part before any possessive suffix is skipped.
    if to_type(ch) == DELIM {
      if in_token {
        word_parts.push(WordPart::new(&chars, word_part_start, i));
        in_token = false;
      }
      // Only strip apostrophe-s after a letter at the end of the input or before another
      // delimiter.
      if has(flags, STEM_ENGLISH_POSSESSIVE)
        && ch == '\''
        && i > 0
        && i < chars.len() - 1
        && (chars[i + 1] == 's' || chars[i + 1] == 'S')
        && to_type(chars[i - 1]) == LETTER
        && (i + 2 == chars.len() || to_type(chars[i + 2]) == DELIM)
      {
        i += 2;
      }
    } else if !in_token {
      in_token = true;
      word_part_start = i;
    } else {
      // Numeric splitting applies in both directions between letters and digits.
      let mut new_token = false;
      if Character::is_letter(last_ch) {
        if Character::is_letter(ch) {
          // For the generated letters the case boundary is directional, from lowercase to
          // uppercase.
          if has(flags, SPLIT_ON_CASE_CHANGE) && last_ch.is_lowercase() && !ch.is_lowercase() {
            new_token = true;
          }
        } else if has(flags, SPLIT_ON_NUMERICS) && Character::is_digit(ch) {
          new_token = true;
        }
      } else {
        assert!(Character::is_digit(last_ch));
        if Character::is_letter(ch) && has(flags, SPLIT_ON_NUMERICS) {
          new_token = true;
        }
      }
      if new_token {
        word_parts.push(WordPart::new(&chars, word_part_start, i));
        word_part_start = i;
      }
    }
    last_ch = ch;
    i += 1;
  }
  // Flush the final part when no delimiter closed it.
  if in_token {
    word_parts.push(WordPart::new(&chars, word_part_start, chars.len()));
  }
  let mut paths = HashSet::new();
  if !word_parts.is_empty() {
    enumerate(flags, 0, text, &word_parts, &mut paths, &mut String::new());
  }
  // The original text and the concatenation of all parts are independent, single-token
  // alternatives to the paths built from individual runs.
  if has(flags, PRESERVE_ORIGINAL) {
    paths.insert(text.to_owned());
  }
  if has(flags, CATENATE_ALL) && !word_parts.is_empty() {
    let mut b = String::new();
    for word_part in &word_parts {
      b.push_str(&word_part.part);
    }
    paths.insert(b);
  }
  paths
}
fn add(path: &mut String, part: &str) {
  if !path.is_empty() {
    path.push(' ');
  }
  path.push_str(part);
}
// Append the entire range as one token. Only the previous token needs a separating space.
fn add_range(path: &mut String, word_parts: &[WordPart], from: usize, to: usize) {
  if !path.is_empty() {
    path.push(' ');
  }
  for part in &word_parts[from..to] {
    path.push_str(&part.part);
  }
}
// Append each part as a separate token on this path.
fn add_with_spaces(path: &mut String, word_parts: &[WordPart], from: usize, to: usize) {
  for part in &word_parts[from..to] {
    add(path, &part.part);
  }
}
// Return the exclusive end of the run of parts with the same type.
fn end_of_run(word_parts: &[WordPart], start: usize) -> usize {
  let mut upto = start + 1;
  while upto < word_parts.len() && word_parts[upto].ty == word_parts[start].ty {
    upto += 1;
  }
  upto
}
// Choose an expansion for each run of letters or digits. Restore the shared path to its saved
// byte length when returning from a branch.
fn enumerate(
  flags: i32,
  upto: usize,
  _text: &str,
  word_parts: &[WordPart],
  paths: &mut HashSet<String>,
  path: &mut String,
) {
  if upto == word_parts.len() {
    if !path.is_empty() {
      paths.insert(path.clone());
    }
  } else {
    let saved_length = path.len();
    let end = end_of_run(word_parts, upto);
    if word_parts[upto].ty == NUMBER {
      // A single part survives even if surrounded by delimiters and number generation is off.
      if has(flags, GENERATE_NUMBER_PARTS) || word_parts.len() == 1 {
        add_with_spaces(path, word_parts, upto, end);
        if has(flags, CATENATE_NUMBERS) {
          // Explore the separate numbers first, then replace them with the joined number.
          enumerate(flags, end, _text, word_parts, paths, path);
          path.truncate(saved_length);
          add_range(path, word_parts, upto, end);
        }
      } else if has(flags, CATENATE_NUMBERS) {
        add_range(path, word_parts, upto, end);
      }
      enumerate(flags, end, _text, word_parts, paths, path);
      path.truncate(saved_length);
    } else {
      assert_eq!(word_parts[upto].ty, LETTER);
      // The single-part exception also applies to a lone word.
      if has(flags, GENERATE_WORD_PARTS) || word_parts.len() == 1 {
        add_with_spaces(path, word_parts, upto, end);
        if has(flags, CATENATE_WORDS) {
          // Finish paths through the individual words before trying their concatenation.
          enumerate(flags, end, _text, word_parts, paths, path);
          path.truncate(saved_length);
          add_range(path, word_parts, upto, end);
        }
      } else if has(flags, CATENATE_WORDS) {
        add_range(path, word_parts, upto, end);
      }
      enumerate(flags, end, _text, word_parts, paths, path);
      path.truncate(saved_length);
    }
  }
}
// Check whole paths as each option introduces new split points or alternative tokens.
#[test]
fn test_basic_graph_splits() -> Result<()> {
  assert_graph_strings(&get_analyzer(0), "PowerShotPlus", &["PowerShotPlus"])?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS),
    "PowerShotPlus",
    &["PowerShotPlus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE),
    "PowerShotPlus",
    &["Power Shot Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE | PRESERVE_ORIGINAL),
    "PowerShotPlus",
    &["PowerShotPlus", "Power Shot Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS),
    "Power-Shot-Plus",
    &["Power Shot Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE),
    "Power-Shot-Plus",
    &["Power Shot Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE | PRESERVE_ORIGINAL),
    "Power-Shot-Plus",
    &["Power-Shot-Plus", "Power Shot Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE),
    "PowerShotPlus",
    &["Power Shot Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE),
    "PowerShot1000Plus",
    &["Power Shot1000Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE),
    "Power-Shot-Plus",
    &["Power Shot Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE | CATENATE_WORDS),
    "PowerShotPlus",
    &["Power Shot Plus", "PowerShotPlus"],
  )?;
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE | CATENATE_WORDS),
    "PowerShot1000Plus",
    &["Power Shot1000Plus", "PowerShot1000Plus"],
  )?;
  assert_graph_strings(
    &get_analyzer(
      GENERATE_WORD_PARTS
        | GENERATE_NUMBER_PARTS
        | SPLIT_ON_CASE_CHANGE
        | CATENATE_WORDS
        | CATENATE_NUMBERS,
    ),
    "Power-Shot-1000-17-Plus",
    &[
      "Power Shot 1000 17 Plus",
      "Power Shot 100017 Plus",
      "PowerShot 1000 17 Plus",
      "PowerShot 100017 Plus",
    ],
  )?;
  assert_graph_strings(
    &get_analyzer(
      GENERATE_WORD_PARTS
        | GENERATE_NUMBER_PARTS
        | SPLIT_ON_CASE_CHANGE
        | CATENATE_WORDS
        | CATENATE_NUMBERS
        | PRESERVE_ORIGINAL,
    ),
    "Power-Shot-1000-17-Plus",
    &[
      "Power-Shot-1000-17-Plus",
      "Power Shot 1000 17 Plus",
      "Power Shot 100017 Plus",
      "PowerShot 1000 17 Plus",
      "PowerShot 100017 Plus",
    ],
  )?;
  Ok(())
}

// Mix both letter cases, digits, hyphens and possessive suffixes to exercise the reference
// splitter and the graph filter on the same boundaries.
fn random_wdf_text() -> String {
  let mut rng = random();
  let mut b = String::new();
  let length = rng.random_range(1..=50);
  for _ in 0..length {
    let surprise_me = rng.random_range(0..37);
    if surprise_me < 10 {
      b.push(rng.random_range('a'..='z'));
    } else if surprise_me < 20 {
      b.push(rng.random_range('A'..='Z'));
    } else if surprise_me < 30 {
      b.push(rng.random_range('0'..='9'));
    } else if surprise_me < 35 {
      b.push(rng.random_range('-'..='-'));
    } else {
      b.push_str("'s");
    }
  }
  b
}
#[test]
fn test_invalid_flag() -> Result<()> {
  let error = WordDelimiterGraphFilter::new(CannedTokenStream::new(vec![]), 1 << 31, None)
    .err()
    .expect("invalid flag");
  assert!(matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
#[test]
fn test_random_paths() -> Result<()> {
  let mut rng = random();
  let iters = at_least(&mut rng, 10);
  for _ in 0..iters {
    let text = random_wdf_text();
    let mut flags = 0;
    if rng.random() {
      flags |= GENERATE_WORD_PARTS;
    }
    if rng.random() {
      flags |= GENERATE_NUMBER_PARTS;
    }
    if rng.random() {
      flags |= CATENATE_WORDS;
    }
    if rng.random() {
      flags |= CATENATE_NUMBERS;
    }
    if rng.random() {
      flags |= CATENATE_ALL;
    }
    if rng.random() {
      flags |= PRESERVE_ORIGINAL;
    }
    if rng.random() {
      flags |= SPLIT_ON_CASE_CHANGE;
    }
    if rng.random() {
      flags |= SPLIT_ON_NUMERICS;
    }
    if rng.random() {
      flags |= STEM_ENGLISH_POSSESSIVE;
    }
    verify(&text, flags)?;
  }
  Ok(())
}

// Compare complete path sets so missing and unexpected alternatives are visible even if the two
// streams contain the same terms. Then check analysis consistency.
fn verify(text: &str, flags: i32) -> Result<()> {
  let expected = slow_wdf(text, flags);
  let actual = get_graph_strings(&get_analyzer(flags), text)?;
  assert_eq!(
    actual,
    expected,
    "text={text} flags={} missing={:?} unexpected={:?}",
    flags_to_string(flags),
    expected.difference(&actual),
    actual.difference(&expected)
  );
  let use_char_filter = true;
  check_analysis_consistency1(&mut random(), &get_analyzer(flags), use_char_filter, text)
}
// With only word parts enabled, neither of the two numeric parts produces output.
#[test]
fn test_only_numbers() -> Result<()> {
  assert_graph_strings(
    &get_analyzer(GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE | SPLIT_ON_NUMERICS),
    "7-586",
    &[],
  )?;
  Ok(())
}
// Without concatenations or a preserved original, only the sequence of parts is reachable.
#[test]
fn test_no_catenate() -> Result<()> {
  assert_graph_strings(
    &get_analyzer(
      GENERATE_WORD_PARTS | GENERATE_NUMBER_PARTS | SPLIT_ON_CASE_CHANGE | SPLIT_ON_NUMERICS,
    ),
    "a-b-c-9-d",
    &["a b c 9 d"],
  )?;
  Ok(())
}
#[test]
fn test_curious_case1() -> Result<()> {
  verify(
    "u-0L-4836-ip4Gw--13--q7--L07E1",
    CATENATE_WORDS
      | CATENATE_ALL
      | SPLIT_ON_CASE_CHANGE
      | SPLIT_ON_NUMERICS
      | STEM_ENGLISH_POSSESSIVE,
  )
}
#[test]
fn test_curious_case2() -> Result<()> {
  verify("u-l-p", CATENATE_ALL)
}
// The preserved spelling and the joined word must reach the same end position.
#[test]
fn test_original_pos_length() -> Result<()> {
  verify(
    "Foo-Bar-Baz",
    CATENATE_WORDS | SPLIT_ON_CASE_CHANGE | PRESERVE_ORIGINAL,
  )
}
#[test]
fn test_curious_case3() -> Result<()> {
  verify(
    "cQzk4-GL0izl0mKM-J8--4m-'s",
    GENERATE_NUMBER_PARTS | CATENATE_NUMBERS | SPLIT_ON_CASE_CHANGE | SPLIT_ON_NUMERICS,
  )
}
// PRESERVE_ORIGINAL emits the empty input once. There are no parts to concatenate.
#[test]
fn test_empty_string() -> Result<()> {
  let mut wdf = WordDelimiterGraphFilter::new(
    CannedTokenStream::new(vec![with_range(Some(""), 0, 0)?]),
    GENERATE_WORD_PARTS | CATENATE_ALL | PRESERVE_ORIGINAL,
    None,
  )?;
  wdf.reset()?;
  assert!(wdf.increment_token()?);
  assert!(!wdf.increment_token()?);
  wdf.end()?;
  wdf.close()
}
// Case-insensitive protection keeps "foo17-bar" intact on every path. The following unprotected
// token still has three alternatives.
#[test]
fn test_protected_words() -> Result<()> {
  let tokens = CannedTokenStream::new(vec![
    with_range(Some("foo17-bar"), 0, 9)?,
    with_range(Some("foo-bar"), 0, 7)?,
  ]);
  let mut protected_words = CharArraySet::new(true);
  protected_words.add_str("foo17-BAR");
  let mut wdf = WordDelimiterGraphFilter::new(
    tokens,
    GENERATE_WORD_PARTS | PRESERVE_ORIGINAL | CATENATE_ALL,
    Some(Arc::new(protected_words)),
  )?;
  assert_graph_strings_stream(
    &mut wdf,
    &["foo17-bar foo bar", "foo17-bar foo-bar", "foo17-bar foobar"],
  )
}
