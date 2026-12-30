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
use crate::core::codecs::block_tree::lucene90_block_tree_terms_writer::Lucene90BlockTreeTermsWriter;
use crate::core::codecs::fields_producer::FieldsProducer;
use crate::core::codecs::lucene101::lucene101_postings_writer::Lucene101PostingsWriter;
use crate::core::codecs::norms_producer::NormsProducer;
use crate::core::codecs::push_postings_writer_base::PushPostingsWriterBase;
use crate::core::index::fields::Fields;
use crate::core::index::mapped_multi_fields::MappedMultiFields;
use crate::core::index::merge_state::MergeStateAccess;
use crate::core::index::multi_fields::MultiFields;
use crate::core::index::reader_slice::ReaderSlice;
use crate::core::index::segment_info::SegmentInfo;
use crate::core::index::segment_write_state::SegmentWriteState;
use crate::core::store::directory::Directory;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;

/// Consumes terms and their postings, including document IDs, frequencies,
/// positions, offsets and payloads. Each implementation writes the postings
/// in its own index format.
///
/// The caller retains ownership of the segment state and segment info. Implementations borrow them
/// only for the duration of each [`Self::write`] or [`Self::merge`] call.
// TODO: Consider computing statistics centrally and exposing only iteration over fields, terms
// and postings to the writer.
pub trait FieldsConsumer: Closeable {
  /// Writes the fields, terms and postings of the target segment described
  /// by `state` and `segment_info`. The writer pulls postings from `fields`
  /// and can traverse them more than once.
  ///
  /// - Compute `doc_freq` and `total_term_freq` for each term and accumulate
  ///   `sum_total_term_freq`, `sum_doc_freq` and the distinct document count
  ///   for each field. The input need not support statistics or count methods.
  /// - A term may have no surviving documents and a field may have no surviving
  ///   terms. Defer writing their entries until the first document or term is
  ///   found so empty entries are omitted.
  /// - Retrieve postings without supplying a live-docs mask. During a merge,
  ///   the document mapping already handles deletions.
  fn write<D1, D2, F, N>(
    &mut self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
    fields: &mut F,
    norms: Option<&N>,
  ) -> Result<()>
  where
    D1: Directory,
    F: Fields,
    N: NormsProducer;
  /// Merges postings into the target described by `state` and `segment_info`.
  ///
  /// The default implementation checks each available producer and creates
  /// a slice for its source reader. Advance the document base by every
  /// reader's `max_doc`, even for readers without a producer, so the slices
  /// stay aligned with the source document maps.
  ///
  /// The mapped [`Fields`] view skips deletions and remaps surviving document
  /// IDs. [`Self::write`] receives that view and the optional norms producer.
  /// Implementations may override this method for strategies such as bulk
  /// copying compatible encoded postings.
  fn merge<D1, D2, N, MS>(
    &mut self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
    merge_state: &MS,
    norms: Option<&N>,
  ) -> Result<()>
  where
    D1: Directory,
    N: NormsProducer,
    MS: MergeStateAccess,
  {
    let producers = merge_state.fields_producers();
    let reader_count = producers.len();
    let producer_count = producers
      .iter()
      .filter(|producer| producer.is_some())
      .count();
    let mut fields = Vec::with_capacity(producer_count);
    let mut slices = Vec::with_capacity(producer_count);

    let mut doc_base = 0;

    for reader_index in 0..reader_count {
      let f = &merge_state.fields_producers()[reader_index];
      let max_doc = merge_state.max_docs()[reader_index];

      if let Some(f) = f {
        f.check_integrity()?;
        slices.push(ReaderSlice::new(doc_base, max_doc, reader_index));
        fields.push(f);
      }

      doc_base += max_doc as usize;
    }

    let field = MultiFields::new(fields, slices);
    let mut merged_fields = MappedMultiFields::new(merge_state.get_meta(), &field);

    self.write(state, segment_info, &mut merged_fields, norms)
  }
}
pub type FieldsConsumerEnum<O> =
  Lucene90BlockTreeTermsWriter<O, PushPostingsWriterBase<Lucene101PostingsWriter<O>>>;

pub enum FieldsConsumerEnum2<A, B> {
  A(A),
  B(B),
}

impl<A, B> Closeable for FieldsConsumerEnum2<A, B>
where
  A: Closeable,
  B: Closeable,
{
  fn close(&mut self) -> Result<()> {
    match self {
      Self::A(inner) => inner.close(),
      Self::B(inner) => inner.close(),
    }
  }
}

impl<A, B> FieldsConsumer for FieldsConsumerEnum2<A, B>
where
  A: FieldsConsumer,
  B: FieldsConsumer,
{
  fn write<D1, D2, F, N>(
    &mut self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
    fields: &mut F,
    norms: Option<&N>,
  ) -> Result<()>
  where
    D1: Directory,
    F: Fields,
    N: NormsProducer,
  {
    match self {
      Self::A(inner) => inner.write(state, segment_info, fields, norms),
      Self::B(inner) => inner.write(state, segment_info, fields, norms),
    }
  }

  fn merge<D1, D2, N, MS>(
    &mut self,
    state: &SegmentWriteState<D1>,
    segment_info: &SegmentInfo<D2>,
    merge_state: &MS,
    norms: Option<&N>,
  ) -> Result<()>
  where
    D1: Directory,
    N: NormsProducer,
    MS: MergeStateAccess,
  {
    match self {
      Self::A(inner) => inner.merge(state, segment_info, merge_state, norms),
      Self::B(inner) => inner.merge(state, segment_info, merge_state, norms),
    }
  }
}
