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
use crate::core::codecs::compound_directory::CompoundDirectory;
use crate::core::codecs::doc_values_producer::DocValuesProducer;
use crate::core::codecs::doc_values_producer::EncodedNumericField;
use crate::core::codecs::field_infos_format::FieldInfosFormat;
use crate::core::codecs::fields_producer::ResolvedTerms;
use crate::core::codecs::live_docs_format::LiveDocsFormat;
use crate::core::codecs::norms_producer::NormsProducer;
use crate::core::codecs::points_reader::PointsReader;

use crate::core::codecs::knn_vectors_reader::KnnVectorsReader;
use crate::core::codecs::{
  Codec, CodecBinaryDocValues, CodecDocValuesProducer, CodecDocValuesSkipper, CodecFieldsProducer,
  CodecKnnVectorsReader, CodecNormsProducer, CodecNumericDocValues, CodecPointsReader,
  CodecSortedDocValues, CodecSortedNumericDocValues, CodecSortedSetDocValues,
  CodecStoredFieldsReader, CodecTermVectorsReader,
};
use crate::core::index::codec_reader::{CodecReader, StoredFieldsType, TermVectorsType};
use crate::core::index::field_info::FieldInfo;
use crate::core::index::field_infos::{FieldInfos, FieldInfosHook};
use crate::core::index::fields::Fields;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::index_reader::{
  CacheHelper, CacheKey, ClosedListener, IndexReader, IndexReaderBase, LeafReaderContextKind,
  ReaderClosedListenerList,
};
use crate::core::index::leaf_metadata::LeafMetaData;
use crate::core::index::leaf_reader::{FieldValueKind, FieldValues, LeafReader};
use crate::core::index::pending_deletes::DocBits;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_core_readers::{
  SegmentCoreReaders, SegmentCoreReadersCacheHelperImpl,
};
use crate::core::index::segment_doc_values::SegmentDocValues;
use crate::core::index::segment_doc_values_producer::SegmentDocValuesProducer;
use crate::core::index::term::Term;
use crate::core::search::knn_collector::KnnCollector;
use crate::core::store::IOContext;
use crate::core::store::directory::Directory;
use crate::core::store::index_input::IndexInput;
use crate::core::util::bits::Bits;
use crate::core::util::clone::TryClone;
use crate::core::util::close::CloseableRef;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::io_utils::IOUtils;
use parking_lot::Mutex;
use std::fmt::{Display, Formatter};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::Ordering as AtomicOrdering;

/// Reads a single segment. Views with different live documents or DocValues
/// generations can share the same immutable core.
pub struct SegmentReader<D>
where
  D: Directory,
{
  pub(crate) si: SegmentCommitInfo<D>,
  // Keep the writer's original segment identity even though this reader owns a snapshot of its
  // commit metadata.
  pub(crate) original_si_id: Arc<str>,
  meta_data: Arc<LeafMetaData>,
  live_docs: Option<DocBits>,
  hard_live_docs: Option<DocBits>,
  // A reader opened from disk subtracts committed hard deletions from max_doc.
  // A reopened reader uses the supplied count, which may include pending changes.
  num_docs: i32,
  core: Arc<SegmentCoreReaders<D::IndexInput>>,
  seg_doc_values: Arc<SegmentDocValues<D::IndexInput>>,
  /// Marks a near-real-time view that can include an in-memory live
  /// document mask or doc values updates beyond the recorded commit.
  pub(crate) is_nrt: bool,
  doc_values_producer: Option<Arc<DocValuesProducers<D::IndexInput>>>,
  field_infos: Arc<FieldInfos>,
  index_base: IndexReaderBase,
  reader_cache_helper: CacheHelperImpl,
}
impl<D> SegmentReader<D>
where
  D: Directory,
{
  pub(crate) fn new(
    si: &SegmentCommitInfo<D>,
    created_version_major: i32,
    context: &IOContext,
  ) -> Result<Self> {
    let meta_data = LeafMetaData::new(
      created_version_major,
      si.info.get_min_version(),
      si.info.get_index_sort(),
      si.info.get_has_blocks(),
    )?;
    let si = si.clone();
    let meta_data = Arc::new(meta_data);

    // Load live docs and DocValues updates from disk for this committed view.
    let is_nrt = false;
    let original_si_id = Arc::clone(&si.info.id_key);
    let index_base = IndexReaderBase::new();
    let reader_cache_helper = CacheHelperImpl::new(&index_base);
    let core = Arc::new(SegmentCoreReaders::new(si.info.dir.as_ref(), &si, context)?);
    let seg_doc_values = Arc::new(SegmentDocValues::new());
    let field_infos = Arc::clone(&core.core_field_infos);
    let mut segment_reader = Self {
      si,
      original_si_id,
      meta_data,
      is_nrt,
      core,
      seg_doc_values,
      hard_live_docs: None,
      live_docs: None,
      num_docs: 0,
      field_infos,
      doc_values_producer: None,
      index_base,
      reader_cache_helper,
    };
    let mut success = false;
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      let si = &segment_reader.si;
      let (hard_live_docs, live_docs) = if si.has_deletions() {
        // The live-document file is separate from the compound file.
        let ld = Arc::new(si.info.get_codec()?.live_docs_format().read_live_docs(
          si.info.dir.as_ref(),
          si,
          &IOContext::read_once_io_context()?,
        )?);
        (Some(ld.clone()), Some(ld))
      } else {
        debug_assert_eq!(si.get_del_count(), 0);
        (None, None)
      };

      segment_reader.hard_live_docs = hard_live_docs;
      segment_reader.live_docs = live_docs;
      segment_reader.num_docs = si.info.max_doc()? - si.get_del_count();

      let field_infos = Self::init_field_infos(si, &segment_reader.core.core_field_infos)?;
      segment_reader.field_infos = field_infos;
      segment_reader.doc_values_producer = Self::init_doc_values_producer(
        si,
        &segment_reader.field_infos,
        &segment_reader.seg_doc_values,
        &segment_reader.core,
      )?;

      debug_assert!(Self::assert_live_docs(
        is_nrt,
        segment_reader.hard_live_docs.as_ref(),
        segment_reader.live_docs.as_ref()
      )?);

      success = true;
      Ok(())
    }));
    // A lock-free commit can disappear while we are opening its files. Close whatever was
    // opened before the failure.
    if !success {
      segment_reader.do_close()?;
    }
    unwrap_caught_result!(result)?;
    Ok(segment_reader)
  }
  /// Reopens a [`SegmentReader`] with shared core resources and a fresh reader cache key.
  /// The caller supplies the live count, combined mask and hard-only mask. An NRT
  /// view can include pending changes. A committed view uses identical masks.
  pub(crate) fn new_from_reader(
    si: &SegmentCommitInfo<D>,
    sr: &SegmentReader<D>,
    live_docs: Option<DocBits>,
    hard_live_docs: Option<DocBits>,
    num_docs: i32,
    is_nrt: bool,
  ) -> Result<Self> {
    let max_doc = si.info.max_doc()?;
    if num_docs > max_doc {
      return Err(LuceneError::illegal_argument(format!(
        "numDocs={} but maxDoc={}",
        num_docs, max_doc
      )));
    }
    if let Some(ld) = &live_docs {
      let len = ld.length();
      if len != max_doc as usize {
        return Err(LuceneError::illegal_argument(format!(
          "maxDoc={} but liveDocs.size()={}",
          max_doc, len
        )));
      }
    }

    let si = si.clone();
    let meta_data = Arc::clone(&sr.meta_data);
    let core = &sr.core;
    let seg_doc_values = &sr.seg_doc_values;
    debug_assert!(Self::assert_live_docs(
      is_nrt,
      hard_live_docs.as_ref(),
      live_docs.as_ref()
    )?);
    let original_si_id = Arc::clone(&si.info.id_key);
    let index_base = IndexReaderBase::new();
    let reader_cache_helper = CacheHelperImpl::new(&index_base);
    core.inc_ref()?;
    let mut segment_reader = Self {
      si,
      original_si_id,
      meta_data,
      is_nrt,
      core: core.clone(),
      seg_doc_values: seg_doc_values.clone(),
      hard_live_docs,
      live_docs,
      num_docs,
      field_infos: Arc::clone(&core.core_field_infos),
      doc_values_producer: None,
      index_base,
      reader_cache_helper,
    };
    let mut success = false;
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      let si = &segment_reader.si;
      let field_infos = Self::init_field_infos(si, &core.core_field_infos)?;
      segment_reader.field_infos = field_infos;
      segment_reader.doc_values_producer =
        Self::init_doc_values_producer(si, &segment_reader.field_infos, seg_doc_values, core)?;
      success = true;
      Ok(())
    }));
    if !success {
      segment_reader.do_close()?;
    }
    unwrap_caught_result!(result)?;
    Ok(segment_reader)
  }
  fn assert_live_docs(
    is_nrt: bool,
    hard_live_docs: Option<&DocBits>,
    live_docs: Option<&DocBits>,
  ) -> Result<bool> {
    match is_nrt {
      true => debug_assert!(
        hard_live_docs.is_none() || live_docs.is_some(),
        "liveDocs must be non-null if hardLiveDocs are non-null"
      ),
      false => debug_assert!(
        match (hard_live_docs, live_docs) {
          (None, None) => true,
          (Some(reader_bits), Some(current_bits)) => Arc::ptr_eq(reader_bits, current_bits),
          _ => false,
        },
        "non-nrt case must have identical liveDocs"
      ),
    }
    Ok(true)
  }
  /// Open the DocValues generations selected by this commit’s field metadata.
  fn init_doc_values_producer(
    si: &SegmentCommitInfo<D>,
    field_infos: &Arc<FieldInfos>,
    seg_doc_values: &SegmentDocValues<D::IndexInput>,
    core: &SegmentCoreReaders<D::IndexInput>,
  ) -> Result<Option<Arc<DocValuesProducers<D::IndexInput>>>> {
    if !field_infos.has_doc_values() {
      return Ok(None);
    }
    let dir = &core.cfs_reader;

    let producer = match si.has_field_updates() {
      true => DocValuesProducers::A(SegmentDocValuesProducer::new(
        si,
        dir.as_ref(),
        &core.core_field_infos,
        field_infos,
        seg_doc_values,
      )?),
      // All fields use the original producer at generation -1.
      false => DocValuesProducers::B(seg_doc_values.get_doc_values_producer(
        -1,
        si,
        dir.as_ref(),
        field_infos.clone(),
      )?),
    };

    Ok(Some(Arc::new(producer)))
  }
  /// Uses the original FieldInfos unless the commit identifies an updated generation.
  fn init_field_infos(
    si: &SegmentCommitInfo<D>,
    core_field_infos: &Arc<FieldInfos>,
  ) -> Result<Arc<FieldInfos>> {
    if !si.has_field_updates() {
      return Ok(core_field_infos.clone());
    }

    // Open updated metadata in the segment directory using the base-36 generation suffix.
    let fis_format = si.info.get_codec()?.field_infos_format();
    let mut digits = [0; 14];
    let segment_suffix =
      crate::core::index::index_file_names::base36(si.get_field_infos_gen(), &mut digits);

    let infos = fis_format.read(
      si.info.dir.as_ref(),
      &si.info,
      segment_suffix,
      &IOContext::read_once_io_context()?,
    )?;

    Ok(Arc::new(infos))
  }
  /// Return the name of the segment this reader is reading.
  pub fn get_segment_name(&self) -> &str {
    &self.si.info.name
  }
  /// Borrows this reader’s snapshot of the segment commit metadata.
  pub fn get_segment_info(&self) -> &SegmentCommitInfo<D> {
    &self.si
  }
  /// Returns the directory this index resides in.
  pub fn directory(&self) -> &D {
    // A reopened reader may still need the original reader's directory after the original has
    // closed.
    self.si.info.dir.as_ref()
  }
  pub fn get_original_segment_info_id(&self) -> &str {
    &self.original_si_id
  }

  /// Returns the hard-only live-document mask. Soft-deleted documents that have
  /// no hard deletion still have a set bit. `None` means there are no hard deletions.
  /// This API is experimental.
  pub fn get_hard_live_docs(&self) -> Result<Option<DocBits>> {
    Ok(self.hard_live_docs.clone())
  }
}
pub enum DocValuesProducers<I>
where
  I: IndexInput,
{
  A(SegmentDocValuesProducer<I>),
  B(Arc<CodecDocValuesProducer<I>>),
}

impl<I> CloseableRef for DocValuesProducers<I>
where
  I: IndexInput,
{
  fn close(&self) -> Result<()> {
    match self {
      Self::A(producer) => producer.close(),
      Self::B(producer) => producer.close(),
    }
  }
}

impl<I> DocValuesProducer for DocValuesProducers<I>
where
  I: IndexInput,
{
  type NumericDocValues = CodecNumericDocValues<I>;

  fn open_encoded_numeric_field(
    &self,
    field: &FieldInfo,
  ) -> Result<Option<Box<dyn EncodedNumericField + '_>>> {
    match self {
      Self::A(producer) => producer.open_encoded_numeric_field(field),
      Self::B(producer) => producer.open_encoded_numeric_field(field),
    }
  }

  fn get_numeric(&self, field: &Arc<FieldInfo>) -> Result<Self::NumericDocValues> {
    match self {
      Self::A(producer) => producer.get_numeric(field),
      Self::B(producer) => producer.get_numeric(field),
    }
  }

  type BinaryDocValues = CodecBinaryDocValues<I>;

  fn get_binary(&self, field: &Arc<FieldInfo>) -> Result<Self::BinaryDocValues> {
    match self {
      Self::A(producer) => producer.get_binary(field),
      Self::B(producer) => producer.get_binary(field),
    }
  }

  type SortedDocValues = CodecSortedDocValues<I>;

  fn get_sorted(&self, field: &Arc<FieldInfo>) -> Result<Self::SortedDocValues> {
    match self {
      Self::A(producer) => producer.get_sorted(field),
      Self::B(producer) => producer.get_sorted(field),
    }
  }

  type SortedNumericDocValues = CodecSortedNumericDocValues<I>;

  fn get_sorted_numeric(&self, field: &Arc<FieldInfo>) -> Result<Self::SortedNumericDocValues> {
    match self {
      Self::A(producer) => producer.get_sorted_numeric(field),
      Self::B(producer) => producer.get_sorted_numeric(field),
    }
  }

  type SortedSetDocValues = CodecSortedSetDocValues<I>;

  fn get_sorted_set(&self, field: &Arc<FieldInfo>) -> Result<Self::SortedSetDocValues> {
    match self {
      Self::A(producer) => producer.get_sorted_set(field),
      Self::B(producer) => producer.get_sorted_set(field),
    }
  }

  type DocValuesSkipper = CodecDocValuesSkipper<I>;

  fn get_skipper(&self, field: &Arc<FieldInfo>) -> Result<Option<Self::DocValuesSkipper>> {
    match self {
      Self::A(producer) => producer.get_skipper(field),
      Self::B(producer) => producer.get_skipper(field),
    }
  }

  fn check_integrity(&self) -> Result<()> {
    match self {
      Self::A(producer) => producer.check_integrity(),
      Self::B(producer) => producer.check_integrity(),
    }
  }

  fn get_merge_instance(&self) -> Result<Option<Self>> {
    match self {
      Self::A(producer) => Ok(producer.get_merge_instance()?.map(Self::A)),
      Self::B(producer) => Ok(producer.get_merge_instance()?.map(Self::B)),
    }
  }
}

impl<D> Display for SegmentReader<D>
where
  D: Directory,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self.si.info.max_doc() {
      Ok(max_doc) => {
        // The formatter already adds the committed hard deletion count. Pass only
        // the remaining difference between max_doc and this reader’s live count.
        let pending_del_count = max_doc - self.num_docs - self.si.get_del_count();
        write!(
          f,
          "{}",
          self
            .si
            .to_string_with_pending_del_count(pending_del_count)?
        )
      },
      Err(e) => write!(f, "{}", e),
    }
  }
}

impl<D> IndexReader for SegmentReader<D>
where
  D: Directory,
{
  type ContextKind = LeafReaderContextKind;

  type TermVectors = TermVectorsType<<Self as CodecReader>::TermVectorsReader>;

  fn term_vectors(&self) -> Result<Self::TermVectors> {
    CodecReader::term_vectors(self)
  }

  fn max_doc(&self) -> Result<i32> {
    // Avoid an open check on this frequently accessed count.
    self.si.info.max_doc()
  }

  fn num_docs(&self) -> Result<i32> {
    // Use the cached count without checking that the reader is open.
    Ok(self.num_docs)
  }

  type StoredFields = StoredFieldsType<<Self as CodecReader>::StoredFieldsReader>;

  fn stored_fields(&self) -> Result<Self::StoredFields> {
    CodecReader::stored_fields(self)
  }

  fn do_close(&self) -> Result<()> {
    let core_result =
      std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.core.dec_ref()));
    let doc_values_result = match &self.doc_values_producer {
      Some(dv) => match dv.as_ref() {
        DocValuesProducers::A(a) => self.seg_doc_values.dec_ref(&a.dv_gens),
        DocValuesProducers::B(_) => self.seg_doc_values.dec_ref(&[-1]),
      },
      None => Ok(()),
    };

    doc_values_result?;
    unwrap_caught_result!(core_result)
  }

  fn notify_reader_closed_listeners(&self) -> Result<()> {
    self.reader_cache_helper.notify_reader_closed_listeners()
  }

  type ReaderCacheHelper = CacheHelperImpl;

  fn get_reader_cache_helper(&self) -> Result<Option<Self::ReaderCacheHelper>> {
    Ok(Some(self.reader_cache_helper.clone()))
  }

  fn doc_freq(&self, term: &Term) -> Result<i32> {
    LeafReader::doc_freq(self, term)
  }

  fn total_term_freq(&self, term: &Term) -> Result<i64> {
    LeafReader::get_total_term_freq(self, term)
  }

  fn get_sum_doc_freq(&self, field: &str) -> Result<i64> {
    LeafReader::get_sum_doc_freq(self, field)
  }

  fn get_doc_count(&self, field: &str) -> Result<i32> {
    LeafReader::get_doc_count(self, field)
  }

  fn get_sum_total_term_freq(&self, field: &str) -> Result<i64> {
    LeafReader::get_sum_total_term_freq(self, field)
  }

  fn index_base(&self) -> &IndexReaderBase {
    &self.index_base
  }
}
impl<D> LeafReader for SegmentReader<D>
where
  D: Directory,
{
  type CacheHelper = SegmentCoreReadersCacheHelperImpl;

  fn get_core_cache_helper(&self) -> Result<Option<Self::CacheHelper>> {
    Ok(Option::from(self.core.get_cache_helper(&self.index_base)))
  }

  type Terms = <<Self as CodecReader>::FieldsProducer as Fields>::Terms;

  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    let FieldValues::Terms(terms) = self.get_field_values(field, None, FieldValueKind::Terms)?
    else {
      return Err(LuceneError::illegal_state(
        "terms lookup returned point values",
      ));
    };
    Ok(terms)
  }

  #[inline(always)]
  fn get_field_values(
    &self,
    field: &str,
    info: Option<&FieldInfo>,
    kind: FieldValueKind,
  ) -> Result<FieldValues<Self::Terms, Self::PointValues>> {
    // Check that the reader is open before resolving metadata. Accept cached metadata
    // only when the name matches and this reader’s field number resolves to the
    // same FieldInfo. Otherwise resolve the name against this reader.
    self.ensure_open()?;
    self.ensure_open()?;
    let cached = if let Some(info) = info
      && info.get_field_number() >= 0
      && matches!(self.field_infos.hook, FieldInfosHook::Default)
      && (std::ptr::eq(info.name.as_str(), field) || info.name == field)
    {
      self
        .field_infos
        .field_info_by_number(info.get_field_number())?
        .filter(|candidate| std::ptr::eq(candidate.as_ref(), info))
    } else {
      None
    };
    let info = match cached {
      Some(info) => Some(info),
      None => self.field_infos.field_info_by_name(field)?,
    };

    match kind {
      FieldValueKind::Terms => {
        let Some(info) = info.filter(|value| *value.get_index_options() != IndexOptions::None)
        else {
          return Ok(FieldValues::Terms(None));
        };
        self.ensure_open()?;
        let postings = self
          .core
          .fields
          .as_deref()
          .ok_or_else(|| LuceneError::illegal_state("postings reader is None"))?;
        postings.terms_for_field(info).map(FieldValues::Terms)
      },
      FieldValueKind::Points => {
        if info.is_none_or(|value| value.get_point_dimension_count() == 0) {
          return Ok(FieldValues::Points(None));
        }
        self.ensure_open()?;
        let points = self
          .core
          .points_reader
          .as_deref()
          .ok_or_else(|| LuceneError::illegal_state("points reader is None"))?;
        points.get_values(field).map(FieldValues::Points)
      },
    }
  }

  type NumericDocValues =
    <<Self as CodecReader>::DocValuesProducer as DocValuesProducer>::NumericDocValues;

  fn get_numeric_doc_values(&self, field: &str) -> Result<Option<Self::NumericDocValues>> {
    CodecReader::get_numeric_doc_values(self, field)
  }

  type BinaryDocValues =
    <<Self as CodecReader>::DocValuesProducer as DocValuesProducer>::BinaryDocValues;

  fn get_binary_doc_values(&self, field: &str) -> Result<Option<Self::BinaryDocValues>> {
    CodecReader::get_binary_doc_values(self, field)
  }

  type SortedDocValues =
    <<Self as CodecReader>::DocValuesProducer as DocValuesProducer>::SortedDocValues;

  fn get_sorted_doc_values(&self, field: &str) -> Result<Option<Self::SortedDocValues>> {
    CodecReader::get_sorted_doc_values(self, field)
  }

  type SortedNumericDocValues =
    <<Self as CodecReader>::DocValuesProducer as DocValuesProducer>::SortedNumericDocValues;

  fn get_sorted_numeric_doc_values(
    &self,
    field: &str,
  ) -> Result<Option<Self::SortedNumericDocValues>> {
    CodecReader::get_sorted_numeric_doc_values(self, field)
  }

  type SortedSetDocValues =
    <<Self as CodecReader>::DocValuesProducer as DocValuesProducer>::SortedSetDocValues;

  fn get_sorted_set_doc_values(&self, field: &str) -> Result<Option<Self::SortedSetDocValues>> {
    CodecReader::get_sorted_set_doc_values(self, field)
  }

  type NormNumericDocValues =
    <<Self as CodecReader>::NormsProducer as NormsProducer>::NumericDocValues;

  fn get_norm_values(&self, field: &str) -> Result<Option<Self::NormNumericDocValues>> {
    CodecReader::get_norm_values(self, field)
  }

  type DocValuesSkipper =
    <<Self as CodecReader>::DocValuesProducer as DocValuesProducer>::DocValuesSkipper;

  fn get_doc_values_skipper(&self, field: &str) -> Result<Option<Self::DocValuesSkipper>> {
    CodecReader::get_doc_values_skipper(self, field)
  }

  type FloatVectorValues =
    <<Self as CodecReader>::KnnVectorsReader as KnnVectorsReader>::FloatVectorValues;

  fn get_float_vector_values(&self, field: &str) -> Result<Option<Self::FloatVectorValues>> {
    CodecReader::get_float_vector_values(self, field)
  }

  type ByteVectorValues =
    <<Self as CodecReader>::KnnVectorsReader as KnnVectorsReader>::ByteVectorValues;

  fn get_byte_vector_values(&self, field: &str) -> Result<Option<Self::ByteVectorValues>> {
    CodecReader::get_byte_vector_values(self, field)
  }

  fn search_nearest_vectors_f32<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<f32>>,
  {
    let target = target.into();
    CodecReader::search_nearest_vectors_f32(self, field, target, knn_collector, accept_docs)
  }

  fn search_nearest_vectors_u8<B, K, TV>(
    &self,
    field: &str,
    target: TV,
    knn_collector: &mut K,
    accept_docs: Option<B>,
  ) -> Result<()>
  where
    B: Bits,
    K: KnnCollector,
    TV: Into<Vec<u8>>,
  {
    let target = target.into();
    CodecReader::search_nearest_vectors_u8(self, field, target, knn_collector, accept_docs)
  }

  fn get_field_infos(&self) -> Result<Arc<FieldInfos>> {
    self.ensure_open()?;
    Ok(self.field_infos.clone())
  }

  type Bits = DocBits;

  fn get_live_docs(&self) -> Result<Option<Self::Bits>> {
    self.ensure_open()?;
    Ok(self.live_docs.clone())
  }

  type PointValues = <<Self as CodecReader>::PointsReader as PointsReader>::PointValuesType;

  fn get_point_values(&self, field: &str) -> Result<Option<Self::PointValues>> {
    let FieldValues::Points(points) = self.get_field_values(field, None, FieldValueKind::Points)?
    else {
      return Err(LuceneError::illegal_state(
        "point values lookup returned terms",
      ));
    };
    Ok(points)
  }

  fn check_integrity(&self) -> Result<()> {
    CodecReader::default_check_integrity(self)?;
    if let Some(dv) = self.core.cfs_reader.as_ref() {
      dv.check_integrity()?;
    }
    Ok(())
  }

  fn get_metadata(&self) -> Result<&LeafMetaData> {
    Ok(self.meta_data.as_ref())
  }
}
impl<D> CodecReader for SegmentReader<D>
where
  D: Directory,
{
  type StoredFieldsReader = CodecStoredFieldsReader<D::IndexInput>;
  type TermVectorsReader = CodecTermVectorsReader<D::IndexInput>;
  type NormsProducer = Arc<CodecNormsProducer<D::IndexInput>>;
  type DocValuesProducer = Arc<DocValuesProducers<D::IndexInput>>;
  type FieldsProducer = Arc<CodecFieldsProducer<D::IndexInput>>;
  type PointsReader = Arc<CodecPointsReader<D::IndexInput>>;
  type KnnVectorsReader = Arc<CodecKnnVectorsReader<D::IndexInput>>;

  fn get_fields_reader(&self) -> Result<Option<Self::StoredFieldsReader>> {
    self.ensure_open()?;
    Ok(Some(self.core.fields_reader_orig.try_clone()?))
  }

  fn get_term_vectors_reader(&self) -> Result<Option<Self::TermVectorsReader>> {
    self.ensure_open()?;
    match &self.core.term_vectors_reader_orig {
      Some(reader) => Ok(Some(reader.try_clone()?)),
      None => Ok(None),
    }
  }

  fn get_norms_reader(&self) -> Result<Option<Self::NormsProducer>> {
    self.ensure_open()?;
    Ok(self.core.norms_producer.clone())
  }

  fn get_doc_values_reader(&self) -> Result<Option<Self::DocValuesProducer>> {
    self.ensure_open()?;
    Ok(self.doc_values_producer.clone())
  }

  fn get_postings_reader(&self) -> Result<Option<Self::FieldsProducer>> {
    self.ensure_open()?;
    Ok(self.core.fields.clone())
  }

  fn get_points_reader(&self) -> Result<Option<Self::PointsReader>> {
    self.ensure_open()?;
    Ok(self.core.points_reader.clone())
  }

  fn get_vector_reader(&self) -> Result<Option<Self::KnnVectorsReader>> {
    Ok(self.core.knn_vectors_reader.clone())
  }
}
#[derive(Clone)]
pub struct CacheHelperImpl {
  cache_key: CacheKey,
  reader_closed_listeners: ReaderClosedListenerList,
}
impl CacheHelperImpl {
  fn new(index_base: &IndexReaderBase) -> Self {
    Self {
      cache_key: CacheKey::new(),
      reader_closed_listeners: Arc::new((index_base.clone(), Mutex::new(Some(Vec::new())))),
    }
  }

  fn notify_reader_closed_listeners(&self) -> Result<()> {
    let listeners = {
      let mut reader_closed_listeners = self.reader_closed_listeners.1.lock();
      reader_closed_listeners.take().unwrap_or_default()
    };
    IOUtils::apply_to_all(listeners.iter().map(Some), |listener| {
      listener.on_close(&self.cache_key)
    })
  }
}
impl CacheHelper for CacheHelperImpl {
  fn get_key(&self) -> CacheKey {
    self.cache_key.clone()
  }

  fn add_closed_listener(&self, listener: Arc<dyn ClosedListener>) -> Result<()> {
    let base = &self.reader_closed_listeners.0;
    if base.state.ref_count.load(AtomicOrdering::SeqCst) <= 0 {
      return Err(LuceneError::already_closed(
        "this IndexReader is closed".to_string(),
      ));
    }
    if base.state.closed_by_child.load(AtomicOrdering::Relaxed) {
      return Err(LuceneError::already_closed(
        "this IndexReader cannot be used anymore as one of its child readers was closed"
          .to_string(),
      ));
    }
    let mut reader_closed_listeners = self.reader_closed_listeners.1.lock();
    let Some(reader_closed_listeners) = reader_closed_listeners.as_mut() else {
      return Err(LuceneError::already_closed(
        "this IndexReader is closed".to_string(),
      ));
    };
    if !reader_closed_listeners
      .iter()
      .any(|existing| Arc::ptr_eq(existing, &listener))
    {
      reader_closed_listeners.push(listener);
    }
    Ok(())
  }
}
pub type DefaultLeafReader<D> = Arc<SegmentReader<D>>;
