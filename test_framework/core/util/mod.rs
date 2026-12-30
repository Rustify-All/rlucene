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
//! General test support. The `lucene_test_case` module provides helpers for
//! randomized analysis, temporary directories, indexing and search fixtures.

use crate::core::document::document::Document;
use crate::core::document::field::Store;
use crate::core::document::string_field::StringField;
use crate::core::index::composite_reader_context::CompositeReaderContext;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::index_writer_config::IndexWriterConfig;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::segment_reader::DefaultLeafReader;
use crate::core::index::standard_directory_reader::StandardDirectoryReader;
use crate::core::search::index_searcher::{DefaultIndexSearcher, IndexSearcher};
use crate::core::store::directory::{DirEnum, MaybeNrtDirEnum, RawDirEnum, RawDirWrapper};
use crate::core::store::fs_lock_factory;
use crate::core::store::nio_fs_directory::NIOFSDirectory;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;
use tempfile::TempDir;

pub mod automaton;
pub mod english;
pub mod fail_on_non_bulk_merges_info_stream;
pub(crate) mod failure_context;
pub mod fst_tester;
pub mod hnsw;
pub mod index_package_access;
pub mod line_file_docs;
pub mod lucene_test_case;
pub mod null_info_stream;
pub mod string_mock_resource_loader;
pub mod test_util;
pub mod test_vector_util;
pub mod throttled_index_output;

pub type DefaultCRReaderShared = Arc<StandardDirectoryReader<DirEnum>>;
pub type DefaultCRReader = StandardDirectoryReader<DirEnum>;
pub type DefaultLRReader = DefaultLeafReader<DirEnum>;
pub type DefaultIRCRC = CompositeReaderContext<DefaultCRReader>;
pub type DefaultIndexSearchCRShared<
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = DefaultIndexSearcher<CompositeReaderContext<DefaultCRReaderShared>, SIM>;
pub type DefaultIndexSearchCR<
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = DefaultIndexSearcher<CompositeReaderContext<DefaultCRReader>, SIM>;
pub type DefaultIndexSearchLR<
  SIM = crate::core::search::similarities_impl::bm25_similarity::BM25Similarity,
> = DefaultIndexSearcher<LeafReaderContext<DefaultLRReader>, SIM>;
pub type DummyCR = DefaultCRReader;

pub(crate) fn dummy_directory() -> Result<Arc<DirEnum>> {
  // Keep the NIO directory but reuse the reader and writer types of the other search tests.
  let directory = NIOFSDirectory::with_lock_factory(
    TempDir::new()?.keep(),
    Arc::new(fs_lock_factory::get_default().into()),
  )?;
  Ok(Arc::new(DirEnum::A(Box::new(RawDirWrapper::new(
    &mut lucene_test_case::random(),
    MaybeNrtDirEnum::Raw(RawDirEnum::Nio(directory)),
  )))))
}

pub(crate) fn dummy_index_searcher(
  dir: Arc<DirEnum>,
) -> Result<DefaultIndexSearcher<CompositeReaderContext<DummyCR>>> {
  let iw = IndexWriter::new(dir, IndexWriterConfig::new()?)?;
  let mut doc = Document::new();
  doc.add(StringField::from_string(
    "id",
    format!("doc-{}", 0),
    Store::No,
  )?);
  iw.add_document(doc)?;
  let reader = iw.get_reader(true, true)?;
  let irc = reader.get_context()?;
  iw.close()?;
  IndexSearcher::new(irc)
}
