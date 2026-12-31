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

#[test]
fn test_alphanumeric() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "B2B", &["b2b"])?;
  assert_analyzes_to6(&mut random(), &a, "2B", &["2b"])?;

  a.close()
}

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
  assert_analyzes_to6(&mut random(), &a, "s-class", &["s", "class"])?;
  assert_analyzes_to6(&mut random(), &a, "t-com", &["t", "com"])?;
  assert_analyzes_to6(&mut random(), &a, "a-class", &["class"])?;

  a.close()
}

#[test]
fn test_company_names() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "AT&T", &["at&t"])?;
  assert_analyzes_to6(&mut random(), &a, "Excite@Home", &["excite@home"])?;

  a.close()
}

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
  assert_analyzes_to7(
    &mut random(),
    &a2,
    "www.nutch.org.",
    &["www.nutch.org"],
    Some(&["<HOST>"]),
  )?;
  a2.close()?;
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

#[test]
fn test_acronyms() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "U.S.A.", &["usa"])?;

  a.close()
}

#[test]
fn test_c_plus_plus_hash() -> Result<()> {
  let mut a = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &a, "C++", &["c"])?;
  assert_analyzes_to6(&mut random(), &a, "C#", &["c"])?;

  a.close()
}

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

#[test]
fn test_java14_bw_compatibility() -> Result<()> {
  let mut sa = ClassicAnalyzer::new();
  assert_analyzes_to6(&mut random(), &sa, "testˆtest", &["test", "test"])?;
  sa.close()?;
  Ok(())
}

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
  // This produces a too-long term.
  let mut doc = Document::new();
  doc.add(TextField::from_string(
    "content",
    format!("abc xyz x{big_term} another term"),
    Store::No,
  )?);
  writer.add_document(&mut doc)?;
  // Make sure we can add another normal document.
  let mut doc = Document::new();
  doc.add(TextField::from_string("content", "abc bbb ccc", Store::No)?);
  writer.add_document(&mut doc)?;
  writer.close()?;
  let reader = directory_reader::open(dir.clone())?;
  for (term, count) in [("abc", 2), ("bbb", 1), ("term", 1), ("another", 1)] {
    assert_eq!(count, reader.doc_freq(&Term::from_text("content", term))?);
  }
  // The massive term still occupies a position.
  let mut tps = get_term_postings_enum(&reader, "content", &BytesRef::from_string("another"))?
    .expect("postings");
  assert_ne!(NO_MORE_DOCS, tps.next_doc()?);
  assert_eq!(1, tps.freq()?);
  assert_eq!(3, tps.next_position()?);
  assert_eq!(2, reader.num_docs()?);
  reader.close()?;
  // Add a term at the exact maximum length and search for it.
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

#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(ClassicAnalyzer::new());
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  Ok(())
}

#[test]
fn test_random_huge_strings() -> Result<()> {
  let a = Arc::new(ClassicAnalyzer::new());
  check_random_data(&mut random(), &a, 10 * random_multiplier(), 8192)?;
  Arc::into_inner(a).expect("released analyzer").close()?;
  Ok(())
}
