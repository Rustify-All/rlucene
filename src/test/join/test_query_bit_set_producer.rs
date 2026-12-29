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
use crate::core::document::document::Document;
use crate::core::index::base_composite_reader::{
  BCRStoredFieldsImpl, BCRTermVectorsImpl, BaseCompositeReader, BaseCompositeReaderBase,
};
use crate::core::index::codec_reader::CodecReader;
use crate::core::index::composite_reader::CompositeReader;
use crate::core::index::directory_reader::{DirectoryReader, DirectoryReaderBase};
use crate::core::index::filter_directory_reader::{FilterDirectoryReader, SubReaderWrapper};
use crate::core::index::index_reader::{CompositeReaderContextKind, IndexReader, IndexReaderBase};
use crate::core::index::index_writer::IndexWriter;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::no_merge_policy::NoMergePolicy;
use crate::core::index::sorting_codec_reader::FilterCodecReaderImpl;
use crate::core::index::term::Term;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::util::bits::Bits;
use crate::core::util::close::CloseableRef;
use crate::core::util::dummy::dummy_comparator::DummyComparator;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::io_utils::IOUtils;
use crate::join::{BitSetProducer, QueryBitSetProducer};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::lucene_test_case::{
  new_directory_shared, new_index_writer_config, random,
};
use std::fmt::{Display, Formatter};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestQueryBitSetProducer;

#[test]
fn test_simple() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(NoMergePolicy::default());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  w.add_document(&mut random, Document::new())?;
  let reader = w.get_reader(&mut random)?;

  let producer = QueryBitSetProducer::new(MatchNoDocsQuery::new());
  let mut searcher = IndexSearcher::new(reader.get_context()?)?;
  searcher.set_query_cache(None);
  assert!(
    producer
      .get_bit_set(&searcher.get_leaf_contexts()?[0], &searcher)?
      .is_none()
  );
  assert_eq!(1, producer.cache.len());

  let producer = QueryBitSetProducer::new(MatchAllDocsQuery::new());
  let bit_set = producer
    .get_bit_set(&searcher.get_leaf_contexts()?[0], &searcher)?
    .unwrap();
  assert_eq!(1, bit_set.length());
  assert!(bit_set.get(0)?);
  assert_eq!(1, producer.cache.len());

  IOUtils::close_with(0..3, |i| match i {
    0 => searcher.get_index_reader().close(),
    1 => w.close(&mut random),
    _ => dir.close(),
  })
}

#[test]
fn test_reader_not_suited_for_caching() -> Result<()> {
  let mut random = random();
  let dir = new_directory_shared(&mut random)?;
  let mut iwc = new_index_writer_config(&mut random)?;
  iwc.set_merge_policy(NoMergePolicy::default());
  let w = RandomIndexWriter::with_config(&mut random, dir.clone(), iwc);
  w.add_document(&mut random, Document::new())?;
  let reader = DummyDirectoryReader::new(w.get_reader(&mut random)?)?;

  let producer = QueryBitSetProducer::new(MatchNoDocsQuery::new());
  let mut searcher = IndexSearcher::new(reader.get_context()?)?;
  searcher.set_query_cache(None);
  assert!(
    producer
      .get_bit_set(&searcher.get_leaf_contexts()?[0], &searcher)?
      .is_none()
  );
  assert_eq!(0, producer.cache.len());

  let producer = QueryBitSetProducer::new(MatchAllDocsQuery::new());
  let bit_set = producer
    .get_bit_set(&searcher.get_leaf_contexts()?[0], &searcher)?
    .unwrap();
  assert_eq!(1, bit_set.length());
  assert!(bit_set.get(0)?);
  assert_eq!(0, producer.cache.len());

  IOUtils::close_with(0..3, |i| match i {
    0 => searcher.get_index_reader().close(),
    1 => w.close(&mut random),
    _ => dir.close(),
  })
}

// a reader whose sole purpose is to not be cacheable
struct DummyDirectoryReader<DR>
where
  DR: DirectoryReader<LeafReader: CodecReader>,
{
  in_: DR,
  base: BaseCompositeReaderBase<Arc<FilterCodecReaderImpl<DR::LeafReader>>>,
  index_base: IndexReaderBase,
}

impl<DR> DummyDirectoryReader<DR>
where
  DR: DirectoryReader<LeafReader: CodecReader>,
{
  fn new(in_: DR) -> Result<Self> {
    let wrapper = DummySubReaderWrapper;
    let readers = wrapper.wrap_readers(in_.get_sequential_sub_readers())?;
    let index_base = IndexReaderBase::new();
    let base = BaseCompositeReaderBase::new::<DummyComparator>(readers, None, &index_base)?;
    Ok(Self {
      in_,
      base,
      index_base,
    })
  }
}

impl<DR> BaseCompositeReader for DummyDirectoryReader<DR> where
  DR: DirectoryReader<LeafReader: CodecReader>
{
}

impl<DR> CompositeReader for DummyDirectoryReader<DR>
where
  DR: DirectoryReader<LeafReader: CodecReader>,
{
  type LeafReader = Arc<FilterCodecReaderImpl<DR::LeafReader>>;
  type SubReader = Self::LeafReader;

  fn get_sequential_sub_readers(&self) -> &[Self::SubReader] {
    self.base.get_sequential_sub_readers()
  }

  fn visit_leaves<F>(&self, visitor: &mut F) -> Result<()>
  where
    F: FnMut(&Self::LeafReader) -> Result<()>,
  {
    for reader in self.get_sequential_sub_readers() {
      visitor(reader)?;
    }
    Ok(())
  }

  fn to_string(&self) -> String {
    format!("DummyDirectoryReader({})", self.in_.to_string())
  }
}

impl<DR> IndexReader for DummyDirectoryReader<DR>
where
  DR: DirectoryReader<LeafReader: CodecReader>,
{
  type ContextKind = CompositeReaderContextKind;

  type TermVectors = BCRTermVectorsImpl<<Self as CompositeReader>::LeafReader>;

  fn term_vectors(&self) -> Result<Self::TermVectors> {
    self.base.term_vector(self)
  }

  fn max_doc(&self) -> Result<i32> {
    Ok(self.base.max_doc())
  }

  fn num_docs(&self) -> Result<i32> {
    self.base.num_docs()
  }

  type StoredFields = BCRStoredFieldsImpl<<Self as CompositeReader>::LeafReader>;

  fn stored_fields(&self) -> Result<Self::StoredFields> {
    self.base.stored_fields(self)
  }

  fn do_close(&self) -> Result<()> {
    self.in_.close()
  }

  type ReaderCacheHelper = DR::ReaderCacheHelper;

  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    Ok(None)
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    self.base.doc_freq(term, self)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    self.base.total_term_freq(term, self)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    self.base.get_sum_doc_freq(field, self)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    self.base.get_doc_count(field, self)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    self.base.get_sum_total_term_freq(field, self)
  }

  fn index_base(&self) -> &IndexReaderBase {
    &self.index_base
  }
}

impl<DR> Display for DummyDirectoryReader<DR>
where
  DR: DirectoryReader<LeafReader: CodecReader>,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "{}", CompositeReader::to_string(self))
  }
}

impl<DR> DirectoryReader for DummyDirectoryReader<DR>
where
  DR: DirectoryReader<DirectoryReader = DR, LeafReader: CodecReader>,
{
  type DirectoryReader = Self;

  fn do_open_if_changed(&self) -> Result<Option<Self::DirectoryReader>> {
    self.wrap_directory_reader(self.in_.do_open_if_changed()?)
  }

  fn do_open_if_changed_with_commit<IC>(
    &self,
    commit: Option<&IC>,
  ) -> Result<Option<Self::DirectoryReader>>
  where
    IC: crate::core::index::index_commit::IndexCommit<Directory = Arc<Self::Directory>>,
  {
    self.wrap_directory_reader(self.in_.do_open_if_changed_with_commit(commit)?)
  }

  fn do_open_if_changed_with_deletes(
    &self,
    writer: &Arc<IndexWriter<Self::Directory>>,
    apply_deletes: bool,
  ) -> Result<Option<Self::DirectoryReader>> {
    self.wrap_directory_reader(
      self
        .in_
        .do_open_if_changed_with_deletes(writer, apply_deletes)?,
    )
  }

  fn get_version(&self) -> Result<i64> {
    self.in_.get_version()
  }

  fn is_current(&self) -> Result<bool> {
    self.in_.is_current()
  }

  type IndexCommit = DR::IndexCommit;

  fn get_index_commit(&self) -> Result<Self::IndexCommit> {
    self.in_.get_index_commit()
  }

  type Directory = DR::Directory;

  fn directory(&self) -> &DirectoryReaderBase<Self::Directory> {
    self.in_.directory()
  }
}

impl<DR> FilterDirectoryReader for DummyDirectoryReader<DR>
where
  DR: DirectoryReader<DirectoryReader = DR, LeafReader: CodecReader>,
{
  type Delegate = DR;

  fn get_delegate(&self) -> &Self::Delegate {
    &self.in_
  }

  type WrapDirectoryReader = Self;

  fn do_wrap_directory_reader(&self, in_: Option<DR>) -> Result<Option<Self>> {
    in_.map(Self::new).transpose()
  }
}

struct DummySubReaderWrapper;

impl<LR> SubReaderWrapper<LR> for DummySubReaderWrapper
where
  LR: CodecReader + Clone,
{
  type LeafReader1 = Self::LeafReader2;

  fn wrap_readers(&self, readers: &[LR]) -> Result<Vec<Self::LeafReader1>> {
    self.default_wrap_readers(readers.to_vec())
  }

  type LeafReader2 = Arc<FilterCodecReaderImpl<LR>>;

  fn wrap(&self, reader: LR) -> Result<Self::LeafReader2> {
    // Keep the original metadata. This filter delegates reads and exposes neither cache helper.
    let wrapped = FilterCodecReaderImpl::new(reader.clone(), reader.get_metadata()?.clone());
    reader.register_parent_reader(wrapped.index_base())?;
    Ok(Arc::new(wrapped))
  }
}
