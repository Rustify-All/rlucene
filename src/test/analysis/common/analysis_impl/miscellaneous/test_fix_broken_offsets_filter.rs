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
use crate::analysis::common::analysis_impl::miscellaneous::fix_broken_offsets_filter::FixBrokenOffsetsFilter;
use crate::core::document::document::Document;
use crate::core::document::{
  field::Field, field_type::FieldType, fields::FieldTokenStreamEnum, text_field::TYPE_NOT_STORED,
};
use crate::core::index::{index_writer::IndexWriter, index_writer_config::IndexWriterConfig};
use crate::core::store::{ByteBuffersDirectory, directory::DirEnum};
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::{canned_token_stream::CannedTokenStream, token};

#[allow(dead_code)] // for quick search
struct TestFixBrokenOffsetsFilter;

#[test]
fn test_bogus_term_vectors() -> Result<()> {
  let dir = DirEnum::for_test(ByteBuffersDirectory::new());
  let iw = IndexWriter::new(dir.clone(), IndexWriterConfig::new()?)?;
  let mut doc = Document::new();
  let mut ft = FieldType::from_ref(&*TYPE_NOT_STORED)?;
  ft.set_store_term_vectors(true)?;
  ft.set_store_term_vector_offsets(true)?;
  let filter = FixBrokenOffsetsFilter::new(CannedTokenStream::new(vec![
    token::with_range(Some("bar"), 5, 10)?,
    token::with_range(Some("bar"), 1, 4)?,
  ]));
  let field = Field::from_token_stream("foo", FieldTokenStreamEnum::custom(filter), ft)?;
  doc.add(field);
  iw.add_document(&mut doc)?;
  iw.close()?;
  dir.close()
}
