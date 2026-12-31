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
use crate::analysis::common::analysis_impl::core::keyword_analyzer::KeywordAnalyzer;
use crate::analysis::common::analysis_impl::core::simple_analyzer::SimpleAnalyzer;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerEnum};
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::string_field::StringField;
use crate::core::document::text_field::TextField;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::standard_directory_reader::StandardDirectoryReader;
use crate::core::index::{BytesRef, directory_reader};
use crate::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
use crate::core::store::byte_buffers_directory::ByteBuffersDirectory;
use crate::core::store::directory::DirEnum;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::check_random_data;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, random, random_multiplier,
};
use crate::test_framework::core::util::test_util::TestUtil;
use std::sync::Arc;

struct TestKeywordAnalyzer {
  directory: Arc<DirEnum>,
  reader: StandardDirectoryReader<DirEnum>,
  analyzer: Arc<SimpleAnalyzer>,
}

impl TestKeywordAnalyzer {
  fn set_up() -> Result<Self> {
    let directory = new_directory_shared(&mut random())?;
    let analyzer = Arc::new(SimpleAnalyzer::new());
    let config =
      IndexWriterConfig::with_analyzer(AnalyzerEnum::Custom(Box::new(analyzer.clone())))?;
    let writer = IndexWriter::new(directory.clone(), config)?;
    let mut doc = Document::new();
    doc.add(StringField::from_string("partnum", "Q36", Store::Yes)?);
    doc.add(TextField::from_string(
      "description",
      "Illidium Space Modulator",
      Store::Yes,
    )?);
    writer.add_document(doc)?;
    writer.close()?;
    let reader = directory_reader::open(directory.clone())?;
    Ok(Self {
      directory,
      reader,
      analyzer,
    })
  }

  fn tear_down(self) -> Result<()> {
    Arc::into_inner(self.analyzer)
      .expect("writer released analyzer")
      .close()?;
    self.reader.close()?;
    self.directory.as_ref().close()
  }
}

#[test]
fn test_mutiple_document() -> Result<()> {
  let fixture = TestKeywordAnalyzer::set_up()?;
  let dir = Arc::new(ByteBuffersDirectory::new());
  let analyzer = Arc::new(KeywordAnalyzer::new());
  let config = IndexWriterConfig::with_analyzer(AnalyzerEnum::Custom(Box::new(analyzer.clone())))?;
  let writer = IndexWriter::new(dir.clone(), config)?;
  let mut doc = Document::new();
  doc.add(TextField::from_string("partnum", "Q36", Store::Yes)?);
  writer.add_document(doc)?;
  let mut doc = Document::new();
  doc.add(TextField::from_string("partnum", "Q37", Store::Yes)?);
  writer.add_document(doc)?;
  writer.close()?;
  drop(writer);

  let reader = directory_reader::open(dir)?;
  let mut random = random();
  let mut td = TestUtil::docs_with_reader(
    &mut random,
    &reader,
    "partnum",
    &BytesRef::from_string("Q36"),
    None,
    0,
  )?
  .expect("Q36");
  assert_ne!(NO_MORE_DOCS, td.next_doc()?);
  let mut td = TestUtil::docs_with_reader(
    &mut random,
    &reader,
    "partnum",
    &BytesRef::from_string("Q37"),
    None,
    0,
  )?
  .expect("Q37");
  assert_ne!(NO_MORE_DOCS, td.next_doc()?);
  Arc::into_inner(analyzer)
    .expect("writer released analyzer")
    .close()?;
  fixture.tear_down()
}

// LUCENE-1441
#[test]
fn test_offsets() -> Result<()> {
  let fixture = TestKeywordAnalyzer::set_up()?;
  let mut analyzer = KeywordAnalyzer::new();
  let mut stream = analyzer.token_stream("field", StringReader::new("abcd").into())?;
  stream
    .get_attribute_source_mut()
    .ensure_packed_token_attributes(&[AttributeKey::Offset]);
  stream.reset()?;
  assert!(stream.increment_token()?);
  assert_eq!(0, stream.get_attribute_source().start_offset()?);
  assert_eq!(4, stream.get_attribute_source().end_offset()?);
  assert!(!stream.increment_token()?);
  stream.end()?;
  stream.close()?;
  analyzer.close()?;
  fixture.tear_down()
}

// Check that a keyword analyzer can consume arbitrary input as one term.
#[test]
fn test_random_strings() -> Result<()> {
  let fixture = TestKeywordAnalyzer::set_up()?;
  let analyzer = Arc::new(KeywordAnalyzer::new());
  check_random_data(&mut random(), &analyzer, 200 * random_multiplier(), 20)?;
  Arc::into_inner(analyzer)
    .expect("released analyzer")
    .close()?;
  fixture.tear_down()
}
