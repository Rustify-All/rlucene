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
use crate::analysis::common::analysis_impl::classic::classic_analyzer::ClassicAnalyzer;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, assert_analyzes_to7, assert_analyzes_to8, check_random_data,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;
#[allow(dead_code)] // for quick search
struct TestClassicAnalyzer;

// Skip a whole overlong match, even if its prefix would fit.
#[test]
fn test_max_term_length() -> Result<()> {
  let mut sa = ClassicAnalyzer::new();
  sa.set_max_token_length(5);
  assert_analyzes_to6(
    &mut random(),
    &sa,
    "ab cd toolong xy z",
    &["ab", "cd", "xy", "z"],
  )?;
  sa.close()?;
  Ok(())
}

// Changing the limit also affects a reused stream. The skipped word leaves a gap before `xy`.
#[test]
fn test_max_term_length2() -> Result<()> {
  let mut sa = ClassicAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &sa,
    "ab cd toolong xy z",
    &["ab", "cd", "toolong", "xy", "z"],
  )?;
  sa.set_max_token_length(5);
  assert_analyzes_to8(
    &mut random(),
    &sa,
    "ab cd toolong xy z",
    &["ab", "cd", "xy", "z"],
    Some(&[1, 1, 2, 1]),
  )?;
  sa.close()?;
  Ok(())
}

// The default limit accepts 255 letters. Adding one letter causes the tokenizer to skip the whole
// word.
#[test]
fn test_max_term_length3() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  let long_term = "a".repeat(255);
  assert_analyzes_to6(
    &mut random(),
    &a,
    &format!("ab cd {long_term} xy z"),
    &["ab", "cd", &long_term, "xy", "z"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    &format!("ab cd {long_term}a xy z"),
    &["ab", "cd", "xy", "z"],
  )?;

  a.close()
}

// Letters and digits can share a token in either order.
#[test]
fn test_alphanumeric() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "B2B", &["b2b"])?;
  assert_analyzes_to6(&mut random(), &a, "2B", &["2b"])?;

  a.close()
}

// Underscores separate ordinary words but can occur inside an email address.
#[test]
fn test_underscores() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "word_having_underscore",
    &["word", "having", "underscore"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "word_with_underscore_and_stopwords",
    &["word", "underscore", "stopwords"],
  )?;

  a.close()
}

// Hyphens, commas and slashes separate words here. Numeric patterns can retain them.
#[test]
fn test_delimiters() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "some-dashed-phrase",
    &["some", "dashed", "phrase"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "dogs,chase,cats",
    &["dogs", "chase", "cats"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "ac/dc", &["ac", "dc"])?;

  a.close()
}

// The tokenizer keeps internal apostrophes. ClassicFilter removes only a final `'s` or `'S`,
// including the suffix of `O'Reilly's`.
#[test]
fn test_apostrophes() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "O'Reilly", &["o'reilly"])?;
  assert_analyzes_to6(&mut random(), &a, "you're", &["you're"])?;
  assert_analyzes_to6(&mut random(), &a, "she's", &["she"])?;
  assert_analyzes_to6(&mut random(), &a, "Jim's", &["jim"])?;
  assert_analyzes_to6(&mut random(), &a, "don't", &["don't"])?;
  assert_analyzes_to6(&mut random(), &a, "O'Reilly's", &["o'reilly"])?;

  a.close()
}

#[test]
fn test_tsa_dash() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  // Lucene through 2.0 treated `s` and `t` as stop words, making these prefixes unsearchable.
  assert_analyzes_to6(&mut random(), &a, "s-class", &["s", "class"])?;
  assert_analyzes_to6(&mut random(), &a, "t-com", &["t", "com"])?;
  // The default English set still removes `a`.
  assert_analyzes_to6(&mut random(), &a, "a-class", &["class"])?;

  a.close()
}

// An ampersand or at sign can join the two parts of a company name.
#[test]
fn test_company_names() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "AT&T", &["at&t"])?;
  assert_analyzes_to6(&mut random(), &a, "Excite@Home", &["excite@home"])?;

  a.close()
}

// LUCENE-1140 covers recognizing a host with a trailing period on the first call.
#[test]
fn test_lucene1140() -> Result<()> {
  let mut analyzer = ClassicAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &analyzer,
    "www.nutch.org.",
    &["www.nutch.org"],
    Some(&["<HOST>"]),
  )?;
  analyzer.close()?;
  Ok(())
}

#[test]
fn test_domain_names() -> Result<()> {
  let mut a2 = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a2, "www.nutch.org", &["www.nutch.org"])?;
  // LUCENE-1068 covers a host followed by a period. Treating it as an acronym used to strip the
  // internal dots as well.
  assert_analyzes_to7(
    &mut random(),
    &a2,
    "www.nutch.org.",
    &["www.nutch.org"],
    Some(&["<HOST>"]),
  )?;
  a2.close()?;
  // Check the same host on a fresh analyzer as well as on the reused stream above.
  let mut a2 = ClassicAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a2,
    "www.nutch.org.",
    &["www.nutch.org"],
    Some(&["<HOST>"]),
  )?;
  a2.close()?;
  Ok(())
}

// Dots and underscores in the local part stay inside the address.
#[test]
fn test_e_mail_addresses() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "test@example.com", &["test@example.com"])?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "first.lastname@example.com",
    &["first.lastname@example.com"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "first_lastname@example.com",
    &["first_lastname@example.com"],
  )?;

  a.close()
}

// Decimals, model numbers and IP addresses stay intact. In a hyphenated number, every other
// segment must contain a digit.
#[test]
fn test_numeric() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "21.35", &["21.35"])?;
  assert_analyzes_to6(&mut random(), &a, "R2D2 C3PO", &["r2d2", "c3po"])?;
  assert_analyzes_to6(&mut random(), &a, "216.239.63.104", &["216.239.63.104"])?;
  assert_analyzes_to6(&mut random(), &a, "1-2-3", &["1-2-3"])?;
  assert_analyzes_to6(&mut random(), &a, "a1-b2-c3", &["a1-b2-c3"])?;
  assert_analyzes_to6(&mut random(), &a, "a1-b-c3", &["a1-b-c3"])?;

  a.close()
}

// A number surrounded by words forms a separate token.
#[test]
fn test_text_with_numbers() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "David has 5000 bones",
    &["david", "has", "5000", "bones"],
  )?;

  a.close()
}

// The analyzer lowercases words even when quotes, punctuation or extra spaces surround them.
#[test]
fn test_various_text() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "C embedded developers wanted",
    &["c", "embedded", "developers", "wanted"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "foo bar FOO BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_analyzes_to6(
    &mut random(),
    &a,
    "foo      bar .  FOO <> BAR",
    &["foo", "bar", "foo", "bar"],
  )?;
  assert_analyzes_to6(&mut random(), &a, "\"QUOTED\" word", &["quoted", "word"])?;

  a.close()
}

// ClassicFilter removes the dots from the acronym before lowercasing.
#[test]
fn test_acronyms() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "U.S.A.", &["usa"])?;

  a.close()
}

// The classic grammar drops the punctuation in both programming language names.
#[test]
fn test_c_plus_plus_hash() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "C++", &["c"])?;
  assert_analyzes_to6(&mut random(), &a, "C#", &["c"])?;

  a.close()
}

// Korean letters stay together within each word. The single-character rule applies to Chinese and
// Japanese ranges.
#[test]
fn test_korean() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(
    &mut random(),
    &a,
    "안녕하세요 한글입니다",
    &["안녕하세요", "한글입니다"],
  )?;

  a.close()
}

// The following cases preserve the token boundaries and types of the original JavaCC grammar
// (LUCENE-966). In a tie between HOST and NUM, the host rule wins.
#[test]
fn test_compliance_file_name() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "2004.jpg",
    &["2004.jpg"],
    Some(&["<HOST>"]),
  )?;

  a.close()
}

// Even a decimal can match the dotted host rule.
#[test]
fn test_compliance_numeric_incorrect() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to7(&mut random(), &a, "62.46", &["62.46"], Some(&["<HOST>"]))?;

  a.close()
}

#[test]
fn test_compliance_numeric_long() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "978-0-94045043-1",
    &["978-0-94045043-1"],
    Some(&["<NUM>"]),
  )?;

  a.close()
}

#[test]
fn test_compliance_numeric_file() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "78academyawards/rules/rule02.html",
    &["78academyawards/rules/rule02.html"],
    Some(&["<NUM>"]),
  )?;

  a.close()
}

#[test]
fn test_compliance_numeric_with_underscores() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "2006-03-11t082958z_01_ban130523_rtridst_0_ozabs",
    &["2006-03-11t082958z_01_ban130523_rtridst_0_ozabs"],
    Some(&["<NUM>"]),
  )?;

  a.close()
}

#[test]
fn test_compliance_numeric_with_dash() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "mid-20th",
    &["mid-20th"],
    Some(&["<NUM>"]),
  )?;

  a.close()
}

// A longer numeric match can span path separators. Once the digit requirement fails, ordinary
// word and host rules take over again.
#[test]
fn test_compliance_many_tokens() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to7(
    &mut random(),
    &a,
    "/money.cnn.com/magazines/fortune/fortune_archive/2007/03/19/8402357/index.htm safari-0-sheikh-zayed-grand-mosque.jpg",
    &[
      "money.cnn.com",
      "magazines",
      "fortune",
      "fortune",
      "archive/2007/03/19/8402357",
      "index.htm",
      "safari-0-sheikh",
      "zayed",
      "grand",
      "mosque.jpg",
    ],
    Some(&[
      "<HOST>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<NUM>",
      "<HOST>",
      "<NUM>",
      "<ALPHANUM>",
      "<ALPHANUM>",
      "<HOST>",
    ]),
  )?;

  a.close()
}

// Preserve the historical word break at U+02C6 MODIFIER LETTER CIRCUMFLEX ACCENT.
#[test]
fn test_java14_bw_compatibility() -> Result<()> {
  let mut sa = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &sa, "testˆtest", &["test", "test"])?;
  sa.close()?;
  Ok(())
}

// An overlong term must leave a position gap while the other terms and the document remain
// searchable.
#[test]
fn test_wicked_long_term() -> Result<()> {
  use crate::core::document::{document::Document, field::Store, text_field::TextField};
  use crate::core::index::{
    BytesRef, directory_reader,
    index_reader::IndexReader,
    index_writer::{IndexWriter, MAX_TERM_LENGTH},
    index_writer_config::IndexWriterConfig,
    multi_terms::get_term_postings_enum,
    postings_enum::PostingsEnum,
    term::Term,
  };
  use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
  use crate::core::store::{ByteBuffersDirectory, directory::DirEnum};
  use crate::core::util::close::CloseableRef;

  let dir = DirEnum::for_test(ByteBuffersDirectory::new());
  let analyzer = ClassicAnalyzer::new();
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::with_analyzer(analyzer)?)?;
  let big_term = "x".repeat(MAX_TERM_LENGTH as usize);
  // The extra `x` puts the ASCII term one byte over the indexing limit. The default analyzer
  // skips it before indexing.
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "content",
    format!("abc xyz x{big_term} another term"),
    Store::No,
  )?);
  writer.add_document(&mut doc)?;
  // Index a second document to check that the skipped term did not disrupt the writer.
  let mut doc = Document::new();
  doc.add(TextField::from_string("content", "abc bbb ccc", Store::No)?);
  writer.add_document(&mut doc)?;
  writer.close()?;
  let reader = directory_reader::open(dir.clone())?;
  // The ordinary terms from both documents must still be indexed.
  for (term, count) in [("abc", 2), ("bbb", 1), ("term", 1), ("another", 1)] {
    assert_eq!(count, reader.doc_freq(&Term::from_text("content", term))?);
  }
  // The skipped term takes position 2, so `another` must appear at position 3.
  let mut tps = get_term_postings_enum(&reader, "content", &BytesRef::from_string("another"))?
    .expect("postings");
  assert_ne!(NO_MORE_DOCS, tps.next_doc()?);
  assert_eq!(1, tps.freq()?);
  assert_eq!(3, tps.next_position()?);
  // The document containing the skipped term still counts.
  assert_eq!(2, reader.num_docs()?);
  reader.close()?;
  // Raise the analysis limit so the term of exactly MAX_TERM_LENGTH bytes reaches the index.
  // Verify it by looking up its document frequency.
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "content",
    big_term.clone(),
    Store::No,
  )?);
  let mut sa = ClassicAnalyzer::new();
  sa.set_max_token_length(100000);
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::with_analyzer(sa)?)?;
  writer.add_document(&mut doc)?;
  writer.close()?;
  let reader = directory_reader::open(dir.clone())?;
  assert_eq!(1, reader.doc_freq(&Term::from_text("content", &big_term))?);
  reader.close()?;
  dir.close()?;
  Ok(())
}

// Exercise the analyzer with randomized short inputs.
#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(ClassicAnalyzer::new());
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  Ok(())
}

// Larger random inputs also exercise scanner refills.
#[test]
fn test_random_huge_strings() -> Result<()> {
  let a = Arc::new(ClassicAnalyzer::new());
  check_random_data(&mut random(), &a, 10 * random_multiplier(), 8192)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  Ok(())
}
