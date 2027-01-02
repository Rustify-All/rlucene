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
use crate::analysis::common::analysis_impl::miscellaneous::word_delimiter_filter::*;
use crate::analysis::common::analysis_impl::miscellaneous::word_delimiter_iterator::DEFAULT_WORD_DELIM_TABLE;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::filtering_token_filter::delegate_filtering_token_filter;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::index::index_writer::MAX_TERM_LENGTH;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to5, assert_analyzes_to6, assert_token_stream_contents1,
  assert_token_stream_contents12, check_analysis_consistency1, check_random_data_with_options,
};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::mock_tokenizer::{KEYWORD, MockTokenizer, WHITESPACE};
use crate::test_framework::core::analysis::token::with_range;
use crate::test_framework::core::util::lucene_test_case::{at_least, random, random_multiplier};
use rand::RngExt;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestWordDelimiterFilter;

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
// Check the offsets of each part and of the concatenation, which spans the intervening delimiter.
#[test]
fn test_offsets() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;

  let mut wdf = WordDelimiterFilter::with_table(
    CannedTokenStream::new(vec![with_range(Some("foo-bar"), 5, 12)?]),
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  );
  assert_token_stream_contents1(
    &mut wdf,
    &["foo", "foobar", "bar"],
    Some(&[5, 5, 9]),
    Some(&[8, 12, 12]),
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

  // The input span is too short for subword offsets. All outputs inherit it, so their offsets
  // tie.
  let mut wdf = WordDelimiterFilter::with_table(
    CannedTokenStream::new(vec![with_range(Some("foo-bar"), 5, 6)?]),
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  );
  assert_token_stream_contents1(
    &mut wdf,
    &["foo", "bar", "foobar"],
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

  let mut wdf = WordDelimiterFilter::with_table(
    CannedTokenStream::new(vec![with_range(Some("übelkeit)"), 7, 16)?]),
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  );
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
// The input span is longer than the text. The single part still skips the opening parenthesis and
// keeps the original end offset.
#[test]
fn test_offset_change2() -> Result<()> {
  let flags = GENERATE_WORD_PARTS
    | GENERATE_NUMBER_PARTS
    | CATENATE_ALL
    | SPLIT_ON_CASE_CHANGE
    | SPLIT_ON_NUMERICS
    | STEM_ENGLISH_POSSESSIVE;

  let mut wdf = WordDelimiterFilter::with_table(
    CannedTokenStream::new(vec![with_range(Some("(übelkeit"), 7, 17)?]),
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  );
  assert_token_stream_contents1(
    &mut wdf,
    &["übelkeit"],
    Some(&[8]),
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

  let mut wdf = WordDelimiterFilter::with_table(
    CannedTokenStream::new(vec![with_range(Some("(übelkeit"), 7, 16)?]),
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  );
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

  let mut wdf = WordDelimiterFilter::with_table(
    CannedTokenStream::new(vec![with_range(Some("(foo,bar)"), 7, 16)?]),
    DEFAULT_WORD_DELIM_TABLE.clone(),
    flags,
    None,
  );
  assert_token_stream_contents1(
    &mut wdf,
    &["foo", "foobar", "bar"],
    Some(&[8, 8, 12]),
    Some(&[11, 15, 15]),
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
  let mut wdf =
    WordDelimiterFilter::with_table(tokenizer, DEFAULT_WORD_DELIM_TABLE.clone(), flags, None);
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
  let mut wdf = WordDelimiterFilter::new(tokenizer, flags, None);
  assert_token_stream_contents12(&mut wdf, output)
}
// Disabling possessive stemming makes the apostrophe an ordinary delimiter, leaving "s" as a
// separate part.
#[test]
fn test_possessives() -> Result<()> {
  do_split_possessive(1, "ra's", &["ra"])?;
  do_split_possessive(0, "ra's", &["ra", "s"])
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
    Ok(components(WordDelimiterFilter::with_table(
      tokenizer,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      Some(protected.clone()),
    )))
  });
  // The legacy filter discards a standalone slash with increment one between terms. The next
  // token still advances by one, even when split or protected.
  assert_analyzes_to5(
    &mut random(),
    &a,
    "LUCENE / SOLR",
    &["LUCENE", "SOLR"],
    Some(&[0, 9]),
    Some(&[6, 13]),
    None,
    Some(&[1, 1]),
    None,
    false,
    None,
  )?;
  assert_analyzes_to5(
    &mut random(),
    &a,
    "LUCENE / solR",
    &["LUCENE", "sol", "solR", "R"],
    Some(&[0, 9, 9, 12]),
    Some(&[6, 12, 13, 13]),
    None,
    Some(&[1, 1, 0, 1]),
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
    Some(&[1, 1, 1]),
    None,
    false,
    None,
  )?;
  let protected = prot_words.clone();
  let mut a2 = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterFilter::with_table(
      LargePosIncTokenFilter::new(tokenizer),
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      Some(protected.clone()),
    )))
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
    &["LUCENE", "sol", "solR", "R"],
    Some(&[0, 9, 9, 12]),
    Some(&[6, 12, 13, 13]),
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
    Ok(components(WordDelimiterFilter::with_table(
      filter,
      DEFAULT_WORD_DELIM_TABLE.clone(),
      flags,
      Some(prot_words.clone()),
    )))
  });
  assert_analyzes_to5(
    &mut random(),
    &a3,
    "lucene.solr",
    &["lucene", "lucenesolr", "solr"],
    Some(&[0, 0, 7]),
    Some(&[6, 11, 11]),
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
    &["lucene", "lucenesolr", "solr"],
    Some(&[4, 4, 11]),
    Some(&[10, 15, 15]),
    None,
    Some(&[2, 0, 1]),
    None,
    false,
    None,
  )?;
  IOUtils::close([&mut a, &mut a2, &mut a3])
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
    Some(&[0, 4, 8, 16]),
    Some(&[3, 7, 15, 20]),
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
    Ok(components(WordDelimiterFilter::new(k_filter, flags, None)))
  })
}
// Check the order and offsets when word, number and whole-token concatenations compete with
// individual parts.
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
    Ok(components(WordDelimiterFilter::new(tokenizer, flags, None)))
  });
  assert_analyzes_to5(
    &mut random(),
    &a,
    "abc-def-123-456",
    &[
      "abc",
      "abcdef",
      "abcdef123456",
      "def",
      "123",
      "123456",
      "456",
    ],
    Some(&[0, 0, 0, 4, 8, 8, 12]),
    Some(&[3, 7, 15, 7, 11, 15, 15]),
    None,
    Some(&[1, 0, 0, 1, 1, 0, 1]),
    None,
    false,
    None,
  )?;
  a.close()
}
// Preserving the original adds a leading token at the same position as the first part and both
// initial concatenations.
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
    Ok(components(WordDelimiterFilter::new(tokenizer, flags, None)))
  });
  assert_analyzes_to5(
    &mut random(),
    &a,
    "abc-def-123-456",
    &[
      "abc-def-123-456",
      "abc",
      "abcdef",
      "abcdef123456",
      "def",
      "123",
      "123456",
      "456",
    ],
    Some(&[0, 0, 0, 0, 4, 8, 8, 12]),
    Some(&[15, 3, 7, 15, 7, 11, 15, 15]),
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
      Ok(components(WordDelimiterFilter::new(
        tokenizer,
        flags,
        protected_words.clone(),
      )))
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
        MockTokenizer::with_automaton(random(), WHITESPACE.clone(), false, MAX_TERM_LENGTH / 2);
      Ok(components(WordDelimiterFilter::new(
        tokenizer,
        flags,
        protected_words.clone(),
      )))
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
      Ok(components(WordDelimiterFilter::new(
        tokenizer,
        flags,
        protected_words.clone(),
      )))
    });
    let use_char_filter = rng.random();
    check_analysis_consistency1(&mut rng, &a, use_char_filter, "")?;
    a.close()?;
  }
  Ok(())
}
// With only word parts enabled, neither of the two numeric parts produces output.
#[test]
fn test_only_numbers() -> Result<()> {
  let flags = GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE | SPLIT_ON_NUMERICS;
  let a = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterFilter::new(tokenizer, flags, None)))
  });
  assert_analyzes_to5(
    &mut random(),
    &a,
    "7-586",
    &[],
    Some(&[]),
    Some(&[]),
    None,
    Some(&[]),
    None,
    false,
    None,
  )?;
  Ok(())
}
// Trimming the trailing delimiter leaves just one part. The single-part rule keeps it even with
// number generation disabled.
#[test]
fn test_number_punct() -> Result<()> {
  let flags = GENERATE_WORD_PARTS | SPLIT_ON_CASE_CHANGE | SPLIT_ON_NUMERICS;
  let a = WdfAnalyzer::new(move || {
    let tokenizer =
      MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
    Ok(components(WordDelimiterFilter::new(tokenizer, flags, None)))
  });
  assert_analyzes_to5(
    &mut random(),
    &a,
    "6-",
    &["6"],
    Some(&[0]),
    Some(&[1]),
    None,
    Some(&[1]),
    None,
    false,
    None,
  )?;
  Ok(())
}
