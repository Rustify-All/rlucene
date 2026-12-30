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
use crate::core::codecs::compound_directory::CompoundDirectoryEnum;
use crate::core::codecs::field_infos_format::FieldInfosFormat;
use crate::core::codecs::norms_format::NormsFormat;
use crate::core::codecs::points_format::PointsFormat;
use crate::core::codecs::postings_format::PostingsFormat;
use crate::core::codecs::stored_fields_format::StoredFieldsFormat;

use crate::core::codecs::term_vectors_format::TermVectorsFormat;

use crate::core::codecs::{
  Codec, CodecFieldsProducer, CodecKnnVectorsReader, CodecNormsProducer, CodecPointsReader,
  CodecStoredFieldsReader, CodecTermVectorsReader, CompoundFormat, DefaultCompoundReaderImpl,
};
use crate::core::index::field_infos::FieldInfos;
use crate::core::index::segment_commit_info::SegmentCommitInfo;
use crate::core::index::segment_read_state::SegmentReadState;
use crate::core::store::IOContext;
use crate::core::store::directory::Directory;
use crate::core::store::index_input::IndexInput;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::io_utils::IOUtils;

use crate::core::codecs::knn_vectors_format::KnnVectorsFormat;
use crate::core::index::index_reader::{
  CacheHelper, CacheKey, ClosedListener, ClosedListenerList, IndexReaderBase,
};
use parking_lot::Mutex;
use std::fmt::{Display, Formatter};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

/// Owns codec readers for the immutable parts of a segment. Reopened segment
/// readers can share this core while using different live documents or DocValues.
pub(crate) struct SegmentCoreReaders<I>
where
  I: IndexInput<IndexInput = I> + Send + Sync,
  I::RandomAccessSlice: Send + Sync,
{
  // Count readers sharing these core resources across reopens.
  pub(crate) ref_: AtomicI32,
  pub(crate) fields: Option<Arc<CodecFieldsProducer<I>>>,
  pub(crate) norms_producer: Option<Arc<CodecNormsProducer<I>>>,
  pub(crate) fields_reader_orig: CodecStoredFieldsReader<I>,
  pub(crate) term_vectors_reader_orig: Option<CodecTermVectorsReader<I>>,
  pub(crate) points_reader: Option<Arc<CodecPointsReader<I>>>,
  pub(crate) knn_vectors_reader: Option<Arc<CodecKnnVectorsReader<I>>>,
  pub(crate) cfs_reader: Option<DefaultCompoundReaderImpl<I>>,
  pub(crate) segment: Arc<str>,
  /// Original field metadata read with an empty suffix. The shared codecs use this
  /// view even when a reopened segment reader sees updated DocValues generations.
  pub(crate) core_field_infos: Arc<FieldInfos>,
  pub(crate) cache_helper: SegmentCoreReadersCacheHelperImpl,
}

impl<I> SegmentCoreReaders<I>
where
  I: IndexInput<IndexInput = I> + Send + Sync,
  I::RandomAccessSlice: Send + Sync,
{
  #[allow(clippy::too_many_arguments)]
  pub(crate) fn new<D>(dir: &D, si: &SegmentCommitInfo<D>, context: &IOContext) -> Result<Self>
  where
    D: Directory<IndexInput = I>,
  {
    let codec = si.info.get_codec()?;
    let use_compound_file = si.info.get_use_compound_file();

    let mut cfs_reader = None;
    let mut fields = None;
    let mut norms_producer = None;
    let mut fields_reader_orig = None;
    let mut term_vectors_reader_orig = None;
    let mut points_reader = None;
    let mut knn_vectors_reader = None;

    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<_> {
      cfs_reader = if use_compound_file {
        Some(codec.compound_format().get_compound_reader(dir, &si.info)?)
      } else {
        None
      };

      // For a compound segment the codec reads from the compound file view. Otherwise it reads
      // the original directory.
      let cfs_dir = match cfs_reader.as_ref() {
        Some(reader) => CompoundDirectoryEnum::A(reader),
        None => CompoundDirectoryEnum::B(dir),
      };

      let segment = Arc::clone(&si.info.name);
      let core_field_infos = Arc::new(
        codec
          .field_infos_format()
          .read(&cfs_dir, &si.info, "", context)?,
      );

      fields_reader_orig = Some(codec.stored_fields_format().fields_reader(
        &cfs_dir,
        &si.info,
        core_field_infos.clone(),
        context,
      )?);

      // Only open term vector files for segments that store them.
      term_vectors_reader_orig = if core_field_infos.has_term_vectors() {
        Some(codec.term_vectors_format().vectors_reader(
          &cfs_dir,
          &si.info,
          core_field_infos.clone(),
          context,
        )?)
      } else {
        None
      };

      let read_state = SegmentReadState::new(&cfs_dir, core_field_infos.clone(), context);

      // Ask the codec for a postings reader only if this segment has indexed terms.
      fields = if core_field_infos.has_postings() {
        Some(Arc::new(
          codec
            .postings_format()
            .fields_producer(&read_state, &si.info)?,
        ))
      } else {
        None
      };

      // No norms file is written for a segment without norms. Avoid asking the codec to open
      // one.
      norms_producer = if core_field_infos.has_norms() {
        Some(Arc::new(
          codec.norms_format().norms_producer(&read_state, &si.info)?,
        ))
      } else {
        None
      };
      points_reader = if core_field_infos.has_point_values() {
        Some(Arc::new(
          codec.points_format().fields_reader(&read_state, &si.info)?,
        ))
      } else {
        None
      };
      knn_vectors_reader = if core_field_infos.has_vector_values() {
        Some(Arc::new(
          codec
            .knn_vectors_format()?
            .fields_reader(&read_state, &si.info)?,
        ))
      } else {
        None
      };

      success = true;
      Ok((segment, core_field_infos))
    }));
    let result = match result {
      Ok(Err(error)) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let is_unexpected_file_read_error = match error.kind() {
          LuceneErrorKind::Eof(_) | LuceneErrorKind::NoSuchFile(_) => true,
          LuceneErrorKind::Io { source, .. } | LuceneErrorKind::IoWithPath { source, .. } => {
            matches!(
              source.kind(),
              std::io::ErrorKind::NotFound | std::io::ErrorKind::UnexpectedEof
            )
          },
          _ => false,
        };
        if is_unexpected_file_read_error {
          let mut corrupt = LuceneError::corrupt_index(format!(
            "Problem reading index from {dir} (resource={dir})"
          ));
          corrupt.add_suppressed(error);
          Err(corrupt)
        } else {
          Err(error)
        }
      })),
      result => result,
    };

    if !success {
      IOUtils::close((
        fields.as_ref(),
        term_vectors_reader_orig.as_ref(),
        fields_reader_orig.as_ref(),
        cfs_reader.as_ref(),
        norms_producer.as_ref(),
        points_reader.as_ref(),
        knn_vectors_reader.as_ref(),
      ))?;
    }
    let (segment, core_field_infos) = unwrap_caught_result!(result)?;
    let fields_reader_orig = match fields_reader_orig.take() {
      Some(fields_reader_orig) => fields_reader_orig,
      None => {
        IOUtils::close((
          fields.as_ref(),
          term_vectors_reader_orig.as_ref(),
          cfs_reader.as_ref(),
          norms_producer.as_ref(),
          points_reader.as_ref(),
          knn_vectors_reader.as_ref(),
        ))?;
        return Err(LuceneError::illegal_state(
          "stored fields reader is missing after successful construction",
        ));
      },
    };
    Ok(SegmentCoreReaders {
      ref_: AtomicI32::new(1),
      fields,
      norms_producer,
      fields_reader_orig,
      term_vectors_reader_orig,
      points_reader,
      knn_vectors_reader,
      cfs_reader,
      segment,
      core_field_infos,
      cache_helper: SegmentCoreReadersCacheHelperImpl::new(),
    })
  }

  #[allow(dead_code)]
  pub(crate) fn get_ref_count(&self) -> i32 {
    self.ref_.load(Ordering::SeqCst)
  }

  pub(crate) fn inc_ref(&self) -> Result<()> {
    match self
      .ref_
      .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
        if count > 0 {
          Some(count.wrapping_add(1))
        } else {
          None
        }
      }) {
      Ok(_) => Ok(()),
      Err(_) => Err(LuceneError::already_closed(
        "SegmentCoreReaders is already closed".to_string(),
      )),
    }
  }
  pub(crate) fn dec_ref(&self) -> Result<()> {
    let count = self.ref_.fetch_sub(1, Ordering::SeqCst) - 1;
    if count == 0 {
      IOUtils::close_with(0..2, |operation| match operation {
        0 => IOUtils::close((
          self.fields.as_ref(),
          self.term_vectors_reader_orig.as_ref(),
          Some(&self.fields_reader_orig),
          self.cfs_reader.as_ref(),
          self.norms_producer.as_ref(),
          self.points_reader.as_ref(),
          self.knn_vectors_reader.as_ref(),
        )),
        _ => self.cache_helper.notify_core_closed_listeners(),
      })?;
    }
    Ok(())
  }
  pub(crate) fn get_cache_helper(
    &self,
    reader_state: &IndexReaderBase,
  ) -> SegmentCoreReadersCacheHelperImpl {
    let mut helper = self.cache_helper.clone();
    helper.reader_state = Some(reader_state.clone());
    helper
  }
}

impl<I> Display for SegmentCoreReaders<I>
where
  I: IndexInput<IndexInput = I> + Send + Sync,
  I::RandomAccessSlice: Send + Sync,
{
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "SegmentCoreReader({})", self.segment)
  }
}

#[derive(Clone)]
pub struct SegmentCoreReadersCacheHelperImpl {
  cache_key: CacheKey,
  core_closed_listeners: ClosedListenerList,
  // Bind a helper to its reader’s open state while sharing the core key and listeners.
  reader_state: Option<IndexReaderBase>,
}
impl Default for SegmentCoreReadersCacheHelperImpl {
  fn default() -> Self {
    Self::new()
  }
}

impl SegmentCoreReadersCacheHelperImpl {
  pub fn new() -> Self {
    Self {
      cache_key: CacheKey::new(),
      core_closed_listeners: Arc::new(Mutex::new(Some(Vec::new()))),
      reader_state: None,
    }
  }

  fn notify_core_closed_listeners(&self) -> Result<()> {
    let listeners = {
      let mut core_closed_listeners = self.core_closed_listeners.lock();
      core_closed_listeners.take().unwrap_or_default()
    };
    IOUtils::apply_to_all(listeners.iter().map(Some), |listener| {
      listener.on_close(&self.cache_key)
    })
  }
}
impl CacheHelper for SegmentCoreReadersCacheHelperImpl {
  fn get_key(&self) -> CacheKey {
    self.cache_key.clone()
  }

  fn add_closed_listener(&self, listener: Arc<dyn ClosedListener>) -> Result<()> {
    if let Some(base) = &self.reader_state {
      if base.state.ref_count.load(Ordering::SeqCst) <= 0 {
        return Err(LuceneError::already_closed(
          "this IndexReader is closed".to_string(),
        ));
      }
      if base.state.closed_by_child.load(Ordering::Relaxed) {
        return Err(LuceneError::already_closed(
          "this IndexReader cannot be used anymore as one of its child readers was closed"
            .to_string(),
        ));
      }
    }
    let mut core_closed_listeners = self.core_closed_listeners.lock();
    let Some(core_closed_listeners) = core_closed_listeners.as_mut() else {
      return Err(LuceneError::already_closed(
        "SegmentCoreReaders is already closed".to_string(),
      ));
    };
    if !core_closed_listeners
      .iter()
      .any(|existing| Arc::ptr_eq(existing, &listener))
    {
      core_closed_listeners.push(listener);
    }
    Ok(())
  }
}
