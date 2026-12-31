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
use crate::analysis::common::analysis_impl::miscellaneous::empty_token_stream::EmptyTokenStream;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::document::document::Document;
use crate::core::document::{
  field::Store, fields::FieldTokenStreamEnum, string_field::StringField, text_field::TextField,
};
use crate::core::index::{index_writer::IndexWriter, index_writer_config::IndexWriterConfig};
use crate::core::store::{ByteBuffersDirectory, directory::DirEnum};
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::close::Closeable;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;

#[allow(dead_code)] // for quick search
struct TestEmptyTokenStream;

#[test]
fn test_consume() -> Result<()> {
  let mut ts = EmptyTokenStream::new();
  for _ in 0..2 {
    ts.reset()?;
    assert!(!ts.increment_token()?);
    ts.end()?;
    ts.close()?;
  }
  Ok(())
}

#[test]
fn test_consume2() -> Result<()> {
  assert_token_stream_contents12(&mut EmptyTokenStream::new(), &[])
}

#[test]
fn test_index_writer_lucene4656() -> Result<()> {
  let dir = DirEnum::for_test(ByteBuffersDirectory::new());
  let writer = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;
  let ts = EmptyTokenStream::new();
  assert!(
    !ts
      .get_attribute_source()
      .has_attribute(AttributeKey::TermToBytesRef)
  );
  let mut doc = Document::new();
  doc.add(StringField::from_string("id", "0", Store::Yes)?);
  doc.add(TextField::from_token_stream(
    "description",
    FieldTokenStreamEnum::custom(ts),
  )?);
  // An empty stream does not need a TermToBytesRefAttribute.
  writer.add_document(&mut doc)?;
  assert_eq!(1, writer.get_doc_stats()?.num_docs);
  writer.close()?;
  dir.close()
}
