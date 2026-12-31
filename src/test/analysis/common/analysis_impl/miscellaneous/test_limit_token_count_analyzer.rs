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
use crate::analysis::common::analysis_impl::miscellaneous::limit_token_count_analyzer::LimitTokenCountAnalyzer;
use crate::core::analysis::analyzer::Analyzer;
use crate::core::document::document::Document;
use crate::core::document::{field::Store, text_field::TextField};
use crate::core::index::{directory_reader, index_reader::IndexReader, term::Term};
use crate::core::index::{index_writer::IndexWriter, index_writer_config::IndexWriterConfig};
use crate::core::store::{ByteBuffersDirectory, directory::DirEnum};
use crate::core::util::close::Closeable;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents16;
use crate::test_framework::core::analysis::mock_analyzer::MockAnalyzer;
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::test_util::TestUtil;

#[allow(dead_code)] // for quick search
struct TestLimitTokenCountAnalyzer;

#[test]
fn test_limit_token_count_analyzer() -> Result<()> {
  for consume_all in [true, false] {
    let mut mock = MockAnalyzer::new(&mut random());
    mock.set_enable_checks(consume_all);
    let mut a = LimitTokenCountAnalyzer::with_consume_all_tokens(mock, 2, consume_all);
    // Only a fully consumed stream is guaranteed to end at the input length.
    assert_token_stream_contents16(
      &mut *a.token_stream_from_text("dummy", "1  2     3  4  5".into())?,
      &["1", "2"],
      Some(&[0, 3]),
      Some(&[1, 4]),
      consume_all.then_some(16),
    )?;
    assert_token_stream_contents16(
      &mut *a.token_stream_from_text("dummy", "1 2 3 4 5".into())?,
      &["1", "2"],
      Some(&[0, 2]),
      Some(&[1, 3]),
      consume_all.then_some(9),
    )?;
    assert_token_stream_contents16(
      &mut *a.token_stream_from_text("dummy", "1  ".into())?,
      &["1"],
      Some(&[0]),
      Some(&[1]),
      consume_all.then_some(3),
    )?;
    assert_token_stream_contents16(
      &mut *a.token_stream_from_text("dummy", "1  2  ".into())?,
      &["1", "2"],
      Some(&[0, 3]),
      Some(&[1, 4]),
      consume_all.then_some(6),
    )?;
    a.close()?;
  }
  Ok(())
}

#[test]
fn test_limit_token_count_index_writer() -> Result<()> {
  for consume_all in [true, false] {
    let dir = DirEnum::for_test(ByteBuffersDirectory::new());
    let limit = TestUtil::next_int(&mut random(), 50, 101_000);
    let mut mock = MockAnalyzer::new(&mut random());
    mock.set_enable_checks(consume_all);
    let a = LimitTokenCountAnalyzer::with_consume_all_tokens(mock, limit, consume_all);
    let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::with_analyzer(a)?)?;
    let mut doc = Document::new();
    let mut text = " a".repeat((limit - 1) as usize);
    text.push_str(" x");
    text.push_str(" z");
    doc.add(TextField::from_string("field", text, Store::No)?);
    writer.add_document(&mut doc)?;
    writer.close()?;
    let reader = directory_reader::open(dir.clone())?;
    assert_eq!(1, reader.doc_freq(&Term::from_text("field", "x"))?);
    assert_eq!(0, reader.doc_freq(&Term::from_text("field", "z"))?);
    reader.close()?;
    dir.close()?;
  }
  Ok(())
}
