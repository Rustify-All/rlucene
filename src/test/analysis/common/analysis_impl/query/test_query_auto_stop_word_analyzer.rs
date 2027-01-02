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
use crate::analysis::common::analysis_impl::query::query_auto_stop_word_analyzer::QueryAutoStopWordAnalyzer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerEnum};
use crate::core::document::{document::Document, field::Store, text_field::TextField};
use crate::core::index::{
  directory_reader, index_reader::IndexReader, index_writer::IndexWriter,
  index_writer_config::IndexWriterConfig, standard_directory_reader::StandardDirectoryReader,
};
use crate::core::store::{ByteBuffersDirectory, directory::DirEnum};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::{
  mock_analyzer::MockAnalyzer, mock_tokenizer::WHITESPACE,
};
use crate::test_framework::core::util::lucene_test_case::random;
use std::sync::Arc;

struct TestQueryAutoStopWordAnalyzer {
  dir: Arc<DirEnum>,
  app_analyzer: Arc<MockAnalyzer>,
  reader: StandardDirectoryReader<DirEnum>,
}
impl TestQueryAutoStopWordAnalyzer {
  fn set_up() -> Result<Self> {
    let varied_field_values = [
      "the", "quick", "brown", "fox", "jumped", "over", "the", "lazy", "boring", "dog",
    ];
    let repetitive_field_values = ["boring", "boring", "vaguelyboring"];
    let dir = DirEnum::for_test(ByteBuffersDirectory::new());
    let app_analyzer = Arc::new(MockAnalyzer::with_automaton(
      &mut random(),
      WHITESPACE.clone(),
      false,
    ));
    let writer = IndexWriter::new(
      dir.clone(),
      IndexWriterConfig::with_analyzer(AnalyzerEnum::Custom(Box::new(app_analyzer.clone())))?,
    )?;
    // Cycle the two vocabularies independently so the same spelling can have different document
    // frequencies in the two fields.
    let num_docs = 200;
    for i in 0..num_docs {
      let mut doc = Document::new();
      let varied_field_value = varied_field_values[i % varied_field_values.len()];
      let repetitive_field_value = repetitive_field_values[i % repetitive_field_values.len()];
      doc.add(TextField::from_string(
        "variedField",
        varied_field_value.to_owned(),
        Store::Yes,
      )?);
      doc.add(TextField::from_string(
        "repetitiveField",
        repetitive_field_value.to_owned(),
        Store::Yes,
      )?);
      writer.add_document(&mut doc)?;
    }
    writer.close()?;
    let reader = directory_reader::open(dir.clone())?;
    Ok(Self {
      dir,
      app_analyzer,
      reader,
    })
  }
  fn tear_down(self) -> Result<()> {
    Arc::into_inner(self.app_analyzer)
      .expect("all wrappers released")
      .close()?;
    self.reader.close()?;
    self.dir.close()
  }
}

// An empty field selection disables filtering even with a frequency limit of one.
#[test]
fn test_no_stopwords() -> Result<()> {
  let fixture = TestQueryAutoStopWordAnalyzer::set_up()?;
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_fields_and_max_doc_freq(
    fixture.app_analyzer.clone(),
    &fixture.reader,
    [] as [&str; 0],
    1,
  )?;
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("variedField", "quick".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &["quick"])?;
  drop(protected_token_stream);
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "boring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &["boring"])?;
  drop(protected_token_stream);
  protected_analyzer.close()?;
  drop(protected_analyzer);
  fixture.tear_down()
}

// The repeated term "boring" occurs in more than 40% of the documents in repetitiveField.
#[test]
fn test_default_stopwords_all_fields() -> Result<()> {
  let fixture = TestQueryAutoStopWordAnalyzer::set_up()?;
  let mut protected_analyzer =
    QueryAutoStopWordAnalyzer::new(fixture.app_analyzer.clone(), &fixture.reader)?;
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "boring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &[])?;
  drop(protected_token_stream);
  protected_analyzer.close()?;
  drop(protected_analyzer);
  fixture.tear_down()
}

// At one half, only "boring" exceeds the limit in repetitiveField. At one quarter,
// "vaguelyboring" also qualifies.
#[test]
fn test_stopwords_all_fields_max_percent_docs() -> Result<()> {
  let fixture = TestQueryAutoStopWordAnalyzer::set_up()?;
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_max_percent_docs(
    fixture.app_analyzer.clone(),
    &fixture.reader,
    1.0 / 2.0,
  )?;
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "boring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &[])?;
  drop(protected_token_stream);
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "vaguelyboring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &["vaguelyboring"])?;
  drop(protected_token_stream);
  protected_analyzer.close()?;
  drop(protected_analyzer);
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_max_percent_docs(
    fixture.app_analyzer.clone(),
    &fixture.reader,
    1.0 / 4.0,
  )?;
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "vaguelyboring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &[])?;
  drop(protected_token_stream);
  protected_analyzer.close()?;
  drop(protected_analyzer);
  fixture.tear_down()
}

// Filtering variedField alone leaves repetitiveField untouched. Adding the second field activates
// its own stop set.
#[test]
fn test_stopwords_per_field_max_percent_docs() -> Result<()> {
  let fixture = TestQueryAutoStopWordAnalyzer::set_up()?;
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_fields_and_max_percent_docs(
    fixture.app_analyzer.clone(),
    &fixture.reader,
    ["variedField"],
    1.0 / 2.0,
  )?;
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "boring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &["boring"])?;
  drop(protected_token_stream);
  protected_analyzer.close()?;
  drop(protected_analyzer);
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_fields_and_max_percent_docs(
    fixture.app_analyzer.clone(),
    &fixture.reader,
    ["variedField", "repetitiveField"],
    1.0 / 2.0,
  )?;
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "boring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &[])?;
  drop(protected_token_stream);
  protected_analyzer.close()?;
  drop(protected_analyzer);
  fixture.tear_down()
}

// With a fixed document count limit, selecting another field adds its qualifying terms to the
// total.
#[test]
fn test_stopwords_per_field_max_doc_freq() -> Result<()> {
  let fixture = TestQueryAutoStopWordAnalyzer::set_up()?;
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_fields_and_max_doc_freq(
    fixture.app_analyzer.clone(),
    &fixture.reader,
    ["repetitiveField"],
    10,
  )?;
  let num_stop_words = protected_analyzer
    .get_stop_words_for_field("repetitiveField")
    .len();
  assert!(num_stop_words > 0, "Should have identified stop words");
  protected_analyzer.close()?;
  drop(protected_analyzer);
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_fields_and_max_doc_freq(
    fixture.app_analyzer.clone(),
    &fixture.reader,
    ["repetitiveField", "variedField"],
    10,
  )?;
  let num_new_stop_words = protected_analyzer
    .get_stop_words_for_field("repetitiveField")
    .len()
    + protected_analyzer
      .get_stop_words_for_field("variedField")
      .len();
  assert!(
    num_new_stop_words > num_stop_words,
    "Should have identified more stop words"
  );
  protected_analyzer.close()?;
  drop(protected_analyzer);
  fixture.tear_down()
}

// Reuse the analyzer across fields. A stop word in repetitiveField must still pass through the
// unselected variedField.
#[test]
fn test_no_field_name_pollution() -> Result<()> {
  let fixture = TestQueryAutoStopWordAnalyzer::set_up()?;
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_fields_and_max_doc_freq(
    fixture.app_analyzer.clone(),
    &fixture.reader,
    ["repetitiveField"],
    10,
  )?;
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "boring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &[])?;
  drop(protected_token_stream);
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("variedField", "boring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &["boring"])?;
  drop(protected_token_stream);
  protected_analyzer.close()?;
  drop(protected_analyzer);
  fixture.tear_down()
}

// Dropping the frequent term at the end of a query must leave the preceding term intact.
#[test]
fn test_token_stream() -> Result<()> {
  let fixture = TestQueryAutoStopWordAnalyzer::set_up()?;
  let mut protected_analyzer = QueryAutoStopWordAnalyzer::with_max_doc_freq(
    MockAnalyzer::with_automaton(&mut random(), WHITESPACE.clone(), false),
    &fixture.reader,
    10,
  )?;
  let mut protected_token_stream =
    protected_analyzer.token_stream_from_text("repetitiveField", "this boring".into())?;
  assert_token_stream_contents12(&mut *protected_token_stream, &["this"])?;
  drop(protected_token_stream);
  protected_analyzer.close()?;
  drop(protected_analyzer);
  fixture.tear_down()
}
