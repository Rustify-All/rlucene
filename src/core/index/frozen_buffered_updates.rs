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
use crate::core::index::binary_doc_values_field_updates::BinaryDocValuesFieldUpdates;
use crate::core::index::buffered_updates::BufferedUpdates;
use crate::core::index::buffered_updates_stream::SegmentState;
use crate::core::index::doc_values_field_updates::{
  DocValuesFieldUpdates, DocValuesFieldUpdatesBase, DocValuesFieldUpdatesEnum,
  SingleValueDocValuesFieldUpdates, SingleValueDocValuesFieldUpdatesBase,
};
use crate::core::index::field_term_iterator::FieldTermIterator;
use crate::core::index::field_updates_buffer::FieldUpdatesBuffer;
use crate::core::index::fields::Fields;
use crate::core::index::index_reader::IndexReader;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::numeric_doc_values_field_updates::{
  NumericDocValuesFieldUpdates, SingleValueNumericDocValuesFieldUpdates,
};
use crate::core::index::postings_enum::NONE;
use crate::core::index::prefix_coded_terms::{PrefixCodedTerms, PrefixCodedTermsBuilder};
use crate::core::index::segment_infos::SegmentInfos;
use crate::core::index::sorter::DocMap;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::{SeekStatus, TermsEnum};
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::Query;
use crate::core::search::score_mode::ScoreMode::CompleteNoScores;
use crate::core::store::directory::Directory;
use crate::core::util::access::ByteSource;
use crate::core::util::accountable::Accountable;
use crate::core::util::bits::Bits;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::info_stream::{InfoStream, InfoStreamMT};
use crate::core::util::int_consumer::IntConsumer;
use crate::core::util::ram_usage_estimator::size_of_array_capacity;
use crate::core::util::{Counter, ToInt};
use parking_lot::lock_api::ReentrantMutexGuard;
use parking_lot::{RawMutex, RawThreadId, ReentrantMutex};
use std::collections::HashMap;
use std::fmt;
use std::fmt::{Display, Formatter};
use std::sync::atomic::AtomicI64;
use std::sync::{
  Arc,
  atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

/// A packet of term deletes, query deletes and doc values updates prepared
/// for publication. Deletes by document ID have already been handled at flush.
///
/// Prefix-code sorted terms before publishing the packet. Application may
/// begin soon after publication, but several indexing threads can hold
/// packets at once and resolution can take time. In the original Lucene
/// measurement the compressed data occupied about 8.3% of its former size.
#[derive(Debug)]
pub(crate) struct FrozenBufferedUpdates {
  info_stream: InfoStreamMT,
  // Delete terms sorted by field and then by term bytes.
  pub delete_terms: PrefixCodedTerms,
  // Each delete query is paired with its exclusive upper document ID limit.
  pub delete_queries: Vec<(Query, i32)>,
  // The update stream sets this flag when it finishes applying the packet.
  pub(crate) applied: AtomicBool,
  pub(crate) apply_lock: ReentrantMutex<()>,
  field_updates: HashMap<Box<str>, Box<FieldUpdatesBuffer>>,
  /// Cumulative count of successful deletions and matching live-document updates
  /// across passes. Multiple requests can count the same document more than once,
  /// even within one field.
  pub(crate) total_del_count: AtomicI64,
  field_updates_count: i32,
  pub(crate) bytes_used: i32,
  // The update stream replaces the initial generation of -1 when it pushes this packet.
  del_gen: i64,
  // A segment-private packet names the only segment it targets. Global packets use None.
  pub(crate) private_segment: Option<Arc<str>>,
}

impl FrozenBufferedUpdates {
  /// Freezes sorted delete terms, finishes the per-field buffers and takes
  /// ownership of the queries and updates. A segment-private packet must
  /// have no term deletes. The stream assigns the generation when pushed.
  pub fn new(
    info_stream: InfoStreamMT,
    updates: &mut BufferedUpdates,
    private_segment: Option<Arc<str>>,
  ) -> Result<Self> {
    debug_assert!(
      private_segment.is_none() || updates.delete_terms.is_empty(),
      "segment private packet should only have del queries"
    );

    let mut builder = PrefixCodedTermsBuilder::new();
    updates
      .delete_terms
      .for_each_ordered(|field, bytes, _| builder.add(field, bytes))?;
    let delete_terms = builder.finish();

    let mut delete_queries = Vec::with_capacity(updates.delete_queries.len());
    // TODO: Group updates to several fields by selector term. Order their document
    // limits so one postings traversal can serve all fields still in range.
    for value in updates.field_updates.values_mut() {
      value.finish()?
    }
    let field_updates_count = updates.num_field_updates.load(Ordering::SeqCst);

    let bytes_used = delete_terms
      .ram_bytes_used()?
      .saturating_add(size_of_array_capacity::<Query>(delete_queries.capacity()))
      .saturating_add(size_of_array_capacity::<i32>(delete_queries.capacity()))
      .saturating_add(updates.field_updates_bytes_used.get()) as i32;
    if info_stream.is_enabled("BD") {
      let (segment_prefix, segment) = match private_segment.as_deref() {
        Some(id) => ("; private segment ", id),
        None => ("", "None"),
      };
      info_stream.message(
        "BD",
        &format!(
          "compressed {} to {} bytes ({:.2}%) for deletes/updates; private segment {segment_prefix}{segment}",
          updates.ram_bytes_used()?,
          bytes_used,
          100.0 * bytes_used as f64 / updates.ram_bytes_used()? as f64,
        ),
      )?;
    }
    // Move the source maps only after the fallible preparation steps. On error the
    // caller still owns the maps, though some field buffers may already be finished.
    for (query, limit) in std::mem::take(&mut updates.delete_queries) {
      delete_queries.push((query, limit));
    }
    let field_updates = std::mem::take(&mut updates.field_updates);
    Ok(Self {
      info_stream,
      delete_terms,
      delete_queries,
      applied: AtomicBool::new(false),
      apply_lock: ReentrantMutex::new(()),
      field_updates,
      total_del_count: AtomicI64::new(0),
      bytes_used,
      field_updates_count,
      del_gen: -1,
      private_segment,
    })
  }
  /// Tries to acquire the packet’s reentrant application lock without waiting.
  pub(crate) fn try_lock(&self) -> Option<ReentrantMutexGuard<'_, RawMutex, RawThreadId, ()>> {
    self.apply_lock.try_lock()
  }
  /// Acquires the application lock, waiting if another thread holds it.
  pub(crate) fn lock(&self) -> ReentrantMutexGuard<'_, RawMutex, RawThreadId, ()> {
    self.apply_lock.lock()
  }

  /// Checks the completion flag while the caller holds the application lock.
  pub(crate) fn is_applied(&self) -> bool {
    debug_assert!(self.apply_lock.is_owned_by_current_thread());
    self.applied.load(Ordering::Relaxed)
  }
  /// While holding the packet lock, resolve term deletes, then query deletes,
  /// then doc values updates against `seg_states`. A segment-private packet
  /// must target just its own segment. The packet must already have a delete
  /// generation and must not have completed.
  ///
  /// Returns the packet's cumulative count, including earlier passes if a
  /// concurrent merge required another pass.
  pub(crate) fn apply<D>(
    &self,
    seg_states: &[SegmentState<D>],
    infos: &SegmentInfos<D>,
  ) -> Result<i64>
  where
    D: Directory + 'static,
  {
    debug_assert!(
      self.apply_lock.is_owned_by_current_thread(),
      "apply() must be called while holding apply_lock"
    );

    if self.del_gen == -1 {
      // No deletion generation has been assigned until this packet is pushed.
      return Err(LuceneError::illegal_argument(
        "gen is not yet set; call BufferedUpdatesStream.push first",
      ));
    }

    debug_assert!(!self.applied.load(Ordering::Relaxed));

    if let Some(ref private_segment) = self.private_segment {
      debug_assert_eq!(
        seg_states.len(),
        1,
        "private packet must target exactly one segment"
      );
      let seg0_id = seg_states[0].reader.get_original_segment_info_id();
      debug_assert!(
        private_segment.as_ref() == seg0_id,
        "privateSegment={} vs seg0={}",
        private_segment,
        seg0_id
      );
    }

    self.total_del_count.fetch_add(
      self.apply_term_deletes(seg_states, infos)?,
      Ordering::Relaxed,
    );
    self.total_del_count.fetch_add(
      self.apply_query_deletes(seg_states, infos)?,
      Ordering::Relaxed,
    );
    self.total_del_count.fetch_add(
      self.apply_doc_values_updates_all(seg_states)?,
      Ordering::Relaxed,
    );
    Ok(self.total_del_count.load(Ordering::Relaxed))
  }
  pub(crate) fn apply_doc_values_updates_all<D>(
    &self,
    seg_states: &[SegmentState<D>],
  ) -> Result<i64>
  where
    D: Directory,
  {
    if self.field_updates.is_empty() {
      return Ok(0);
    }

    let start = Instant::now();
    let mut update_count: i64 = 0;

    for seg_state in seg_states {
      if self.del_gen() < seg_state.del_gen {
        // Skip segments newer than this update packet.
        continue;
      }
      if seg_state.rld.ref_count() == 1 {
        // Our reader holds the last reference to a segment merged away during resolution.
        // Skip this input and apply the packet to the merge output on the next pass.
        continue;
      }

      let is_segment_private_deletes = self.private_segment.is_some();

      if !self.field_updates.is_empty() {
        update_count += Self::apply_doc_values_updates(
          seg_state,
          &self.field_updates,
          self.del_gen,
          is_segment_private_deletes,
        )?;
      }
    }

    if self.info_stream.is_enabled("BD") {
      let elapsed_ms = start.elapsed().as_secs_f64() * 1_000.0;
      self.info_stream.message(
        "BD",
        &format!(
          "applyDocValuesUpdates {:.1} msec for {} segments, {} field updates; {} new updates",
          elapsed_ms,
          seg_states.len(),
          self.field_updates_count,
          update_count
        ),
      )?;
    }

    Ok(update_count)
  }
  pub(crate) fn apply_doc_values_updates<D>(
    seg_state: &SegmentState<D>,
    updates: &HashMap<Box<str>, Box<FieldUpdatesBuffer>>,
    del_gen: i64,
    segment_private_deletes: bool,
  ) -> Result<i64>
  where
    D: Directory,
  {
    // TODO: For each field, process updates in reverse order and mark updated documents in a
    // bit set. The newest change would win on the first visit, and earlier terms could skip
    // those documents altogether.
    let mut update_count: i64 = 0;

    // Resolve all fields of this segment privately so a lookup failure in one
    // field cannot publish earlier fields during resolution.
    let mut resolved_updates = Vec::new();

    for (update_field, value) in updates.iter() {
      let is_numeric = value.is_numeric();
      let mut iterator = value.iterator()?;
      let mut term_docs_iterator = TermDocsIterator::new(
        TermsProviderImpl2::new(seg_state.reader.as_ref()),
        iterator.is_sorted_terms(),
      );
      let mut field_update = None;

      // Requests are already grouped by target field. Within a field the last
      // update to a document wins, even when successive requests have the same
      // document limit. Preserve request order unless the buffer can safely sort
      // identical numeric assignments by selector term. More general reordering
      // would require an update generation to break ties.
      while let Some(buffered_update) = iterator.next_value()? {
        let term_value = buffered_update.term_value.ok_or_else(|| {
          LuceneError::illegal_state(format!(
            "buffered update for field [{}] has no term value",
            buffered_update.term_field
          ))
        })?;
        if let Some(doc_id_set_iterator) =
          term_docs_iterator.next_term(buffered_update.term_field, term_value)?
        {
          // The limit belongs to the segment from the same generation.
          // All documents in older segments predate the request.
          let limit = if del_gen == seg_state.del_gen {
            debug_assert!(segment_private_deletes);
            buffered_update.doc_upto
          } else {
            i32::MAX
          };

          let (long_value, binary_value) = if !buffered_update.has_value {
            (-1, None)
          } else {
            (
              buffered_update.numeric_value,
              buffered_update.binary_value.as_ref(),
            )
          };

          let update = if let Some(update) = &mut field_update {
            update
          } else {
            let max_doc = seg_state.reader.max_doc()?;
            let field = Arc::<str>::from(update_field.as_ref());
            let v = if is_numeric {
              if value.has_single_value() {
                let sub = SingleValueNumericDocValuesFieldUpdates::new(value.get_numeric_value(0)?);
                let sub_type = sub.sub_type();
                let sub = SingleValueDocValuesFieldUpdates::new(sub, max_doc, del_gen, sub_type)?;
                let sub_type = sub.sub_type();
                DocValuesFieldUpdates::new(max_doc, del_gen, field, sub_type, sub)?
              } else {
                let sub = NumericDocValuesFieldUpdates::with_range(
                  value.get_min_numeric(),
                  value.get_max_numeric(),
                )?;
                let sub_type = sub.sub_type();
                DocValuesFieldUpdates::new(max_doc, del_gen, field, sub_type, sub)?
              }
            } else {
              let sub = BinaryDocValuesFieldUpdates::new()?;
              let sub_type = sub.sub_type();
              DocValuesFieldUpdates::new(max_doc, del_gen, field, sub_type, sub)?
            };
            field_update.insert(v)
          };
          let count = if !buffered_update.has_value {
            let mut consumer = ResetDocValuesConsumer { update };
            Self::apply_update_docs(
              seg_state,
              doc_id_set_iterator,
              limit,
              segment_private_deletes,
              &mut consumer,
            )?
          } else if is_numeric {
            let mut consumer = NumericDocValuesConsumer { update, long_value };
            Self::apply_update_docs(
              seg_state,
              doc_id_set_iterator,
              limit,
              segment_private_deletes,
              &mut consumer,
            )?
          } else {
            let mut consumer = BinaryDocValuesConsumer {
              update,
              binary_value,
            };
            Self::apply_update_docs(
              seg_state,
              doc_id_set_iterator,
              limit,
              segment_private_deletes,
              &mut consumer,
            )?
          };
          update_count += count;
        }
      }
      if let Some(update) = field_update
        && update.any()
      {
        // Use the same allocation while staging and after publishing.
        resolved_updates.push(Arc::new(update));
      }
    }

    // All lookups succeeded. Finish and publish one field at a time. A later
    // failure here does not roll back fields already added to this segment.
    for mut update in resolved_updates {
      Arc::get_mut(&mut update)
        .ok_or_else(|| LuceneError::illegal_state("staged doc values update is shared"))?
        .finish()?;
      seg_state.rld.add_dv_update(update)?;
    }

    Ok(update_count)
  }
  fn apply_update_docs<D, P, C>(
    seg_state: &SegmentState<D>,
    doc_id_set_iterator: &mut P,
    limit: i32,
    segment_private_deletes: bool,
    doc_id_consumer: &mut C,
  ) -> Result<i64>
  where
    D: Directory,
    P: DocIdSetIterator,
    C: IntConsumer,
  {
    let mut update_count = 0;
    let accept_docs = seg_state.rld.get_live_docs();
    if let Some(sort_map) = seg_state.rld.sort_map.as_ref()
      && segment_private_deletes
    {
      // Flush-time sorting changed the order. Check every match against its original doc ID.
      loop {
        let doc = doc_id_set_iterator.next_doc()?;
        if doc == NO_MORE_DOCS {
          break;
        }

        let live = match accept_docs.as_ref() {
          None => true,
          Some(bits) => bits.get(doc as usize)?,
        };
        if live {
          // Compare the original ID with the limit, then update the sorted ID.
          if sort_map.new_to_old(doc)? < limit {
            doc_id_consumer.accept(doc)?;
            update_count += 1;
          }
        }
      }
    } else {
      loop {
        let doc = doc_id_set_iterator.next_doc()?;
        if doc == NO_MORE_DOCS {
          break;
        }
        if doc >= limit {
          break; // IDs are increasing in the same order as the limit.
        }

        let live = match accept_docs.as_ref() {
          None => true,
          Some(bits) => bits.get(doc as usize)?,
        };
        if live {
          doc_id_consumer.accept(doc)?;
          update_count += 1;
        }
      }
    }
    Ok(update_count)
  }
  fn apply_query_deletes<D>(
    &self,
    seg_states: &[SegmentState<D>],
    infos: &SegmentInfos<D>,
  ) -> Result<i64>
  where
    D: Directory + 'static,
  {
    if self.delete_queries.is_empty() {
      return Ok(0);
    }

    let mut del_count: i64 = 0;
    for seg_state in seg_states.iter() {
      if self.del_gen < seg_state.del_gen {
        // Skip segments newer than this delete packet.
        continue;
      }

      if seg_state.rld.ref_count() == 1 {
        // This reader holds the last reference to a merged input. A later pass
        // will visit the merge output.
        continue;
      }

      let info = infos
        .index_of(&seg_state.rld.info_id)
        .ok_or_else(|| LuceneError::illegal_state("segment is missing"))?;
      let mut reader_context = seg_state.reader.clone().get_context()?;

      for (query0, query_limit) in self.delete_queries.iter().cloned() {
        let limit = if self.del_gen == seg_state.del_gen {
          debug_assert!(self.private_segment.is_some());
          query_limit
        } else {
          i32::MAX
        };

        let mut searcher = IndexSearcher::new(reader_context)?;
        let query_result = (|| -> Result<()> {
          searcher.set_query_cache(None);
          let query = searcher.rewrite(query0)?;
          let weight = searcher.create_weight(query, CompleteNoScores, 1.0)?;
          let scorer = weight.scorer(&searcher.reader_context, &searcher)?;

          if let Some(mut scorer) = scorer {
            let it = &mut scorer;
            if let (Some(sort_map), true) = (seg_state.rld.sort_map.as_ref(), limit != i32::MAX) {
              debug_assert!(self.private_segment.is_some());

              // Sorting at flush can put matches on both sides of the original limit.
              loop {
                let doc_id = it.next_doc()?;
                if doc_id == NO_MORE_DOCS {
                  break;
                }
                // Check the original document ID before deleting the sorted document.
                if sort_map.new_to_old(doc_id)? < limit
                  && seg_state.rld.delete(doc_id, info, None)?
                {
                  del_count += 1;
                }
              }
            } else {
              let mut doc_id;
              loop {
                doc_id = it.next_doc()?;
                if doc_id >= limit {
                  break;
                }
                if seg_state.rld.delete(doc_id, info, None)? {
                  del_count += 1;
                }
              }
            }
          }
          Ok(())
        })();
        // Keep the same context identity for the next query and reclaim its owner
        // before propagating an error from query processing.
        reader_context = searcher.reader_context;
        query_result?;
      }
    }

    Ok(del_count)
  }
  fn apply_term_deletes<D>(
    &self,
    seg_states: &[SegmentState<D>],
    infos: &SegmentInfos<D>,
  ) -> Result<i64>
  where
    D: Directory,
  {
    if self.delete_terms.size() == 0 {
      return Ok(0);
    }

    debug_assert!(self.private_segment.is_none());

    let start = Instant::now();
    let mut del_count: i64 = 0;

    for seg_state in seg_states {
      debug_assert!(
        seg_state.del_gen != self.del_gen(),
        "segState.delGen={} vs this.gen={}",
        seg_state.del_gen,
        self.del_gen()
      );
      // A newer segment is beyond the scope of this delete packet.
      if seg_state.del_gen > self.del_gen() {
        continue;
      }

      if seg_state.rld.ref_count() == 1 {
        // We hold the last reference to a merged input. Retry deletes on the merge output.
        continue;
      }

      let info = infos
        .index_of(&seg_state.rld.info_id)
        .ok_or_else(|| LuceneError::illegal_state("not find in IndexWriter's SegmentInfos"))?;
      let mut iter = self.delete_terms.iterator()?;
      {
        let mut inner = seg_state.rld.inner.lock();
        let mut term_docs_iter =
          TermDocsIterator::new(TermsProviderImpl2::new(&seg_state.reader), true);
        while iter.set_next()? {
          if let Some(it) = term_docs_iter.next_term(iter.field(), &iter.builder.bytes_ref)? {
            loop {
              let doc_id = it.next_doc()?;
              if doc_id == NO_MORE_DOCS {
                break;
              }
              // No document ID cutoff is needed here. Term deletes were already applied on
              // flush, so only earlier segments remain to be visited.
              if seg_state.rld.delete(doc_id, info, Some(&mut inner))? {
                del_count += 1;
              }
            }
          }
        }
      }
    }

    if self.info_stream.is_enabled("BD") {
      let elapsed_ms = start.elapsed().as_secs_f64() * 1_000.0;
      self.info_stream.message(
        "BD",
        &format!(
          "applyTermDeletes took {:.2} msec for {} segments and {} del terms; {} new deletions",
          elapsed_ms,
          seg_states.len(),
          self.delete_terms.size(),
          del_count
        ),
      )?;
    }

    Ok(del_count)
  }
  pub fn set_del_gen(&mut self, del_gen: i64) {
    debug_assert!(
      self.del_gen == -1,
      "del_gen was already previously set to {}",
      self.del_gen
    );
    self.del_gen = del_gen;
    self.delete_terms.set_del_gen(del_gen);
  }

  pub fn del_gen(&self) -> i64 {
    debug_assert!(self.del_gen != -1);
    self.del_gen
  }
  pub(crate) fn any(&self) -> bool {
    self.delete_terms.size() > 0 || !self.delete_queries.is_empty() || self.field_updates_count > 0
  }
}

impl Display for FrozenBufferedUpdates {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(f, "delGen={}", self.del_gen)?;
    if self.delete_terms.size() != 0 {
      write!(f, " unique deleteTerms={}", self.delete_terms.size())?;
    }
    if !self.delete_queries.is_empty() {
      write!(f, " numDeleteQueries={}", self.delete_queries.len())?;
    }
    if self.field_updates_count > 0 {
      write!(f, " fieldUpdates={}", self.field_updates_count)?;
    }
    if self.bytes_used != 0 {
      write!(f, " bytesUsed={}", self.bytes_used)?;
    }
    if let Some(ref seg) = self.private_segment {
      write!(f, " privateSegment={seg}")?;
    }

    Ok(())
  }
}
/// Looks up a selector field and term, returning a mutable postings iterator
/// on a match. Retains the field iterator and offers the previous postings
/// iterator for reuse. Ordered requests can seek forward from the current
/// term. Unordered requests use exact seeks.
pub(crate) struct TermDocsIterator<P>
where
  P: TermsProvider,
  <P as TermsProvider>::Terms:,
{
  provider: P,
  field: Option<String>,
  terms_enum: Option<<<P as TermsProvider>::Terms as Terms>::TermsEnum>,
  postings_enum: Option<Disi<P>>,
  sorted_terms: bool,
  #[cfg(debug_assertions)]
  last_term: Option<BytesRef<Vec<u8>>>, // Checks ordering within one field in debug builds.
}

impl<P> TermDocsIterator<P>
where
  P: TermsProvider,
{
  pub(crate) fn new(provider: P, sorted_terms: bool) -> Self {
    TermDocsIterator {
      provider,
      field: None,
      terms_enum: None,
      postings_enum: None,
      sorted_terms,
      #[cfg(debug_assertions)]
      last_term: None,
    }
  }
  fn set_field(&mut self, field: &str) -> Result<()> {
    if self.field.as_deref() != Some(field) {
      field.clone_into(self.field.get_or_insert_default());

      match self.provider.terms(field)? {
        Some(terms) => {
          let mut terms_enum = terms.iterator()?;
          if self.sorted_terms {
            // Each field starts an independent sequence of ordered requests.
            #[cfg(debug_assertions)]
            {
              self.last_term = None;
            }
            if terms_enum.next()?.is_none() {
              self.terms_enum = None;
              return Ok(());
            }
          }
          self.terms_enum = Some(terms_enum);
        },
        _ => {
          self.terms_enum = None;
        },
      }
    }
    Ok(())
  }
  pub(crate) fn next_term<BS: ByteSource>(
    &mut self,
    field: &str,
    term: &BytesRef<BS>,
  ) -> Result<Option<&mut Disi<P>>> {
    self.set_field(field)?;

    if let Some(terms_enum) = self.terms_enum.as_mut() {
      if self.sorted_terms {
        #[cfg(debug_assertions)]
        Self::assert_sorted(self.sorted_terms, &mut self.last_term, term)?;
        // The current term is a lower bound for the remaining search. Reuse it
        // on equality and seek forward only when the target is greater. A ceiling
        // seek that misses can still position us for the next request.
        let cmp = {
          let reader_term = terms_enum.term()?;
          term.as_byte_slice().cmp(reader_term.as_bytes()).to_int()
        };

        return if cmp < 0 {
          Ok(None) // requested term does not exist in this segment
        } else if cmp == 0 {
          self.get_docs().map(Some)
        } else {
          match terms_enum.seek_ceil(term)? {
            SeekStatus::Found => self.get_docs().map(Some),
            SeekStatus::NotFound => Ok(None),
            SeekStatus::End => {
              // No later request for this field can match in this segment.
              self.terms_enum = None;
              Ok(None)
            },
          }
        };
      } else if terms_enum.seek_exact(term)? {
        return self.get_docs().map(Some);
      }
    }

    Ok(None)
  }
  #[cfg(debug_assertions)]
  fn assert_sorted<BS: ByteSource>(
    sorted_terms: bool,
    last_term: &mut Option<BytesRef<Vec<u8>>>,
    term: &BytesRef<BS>,
  ) -> Result<()> {
    debug_assert!(sorted_terms);
    if let Some(last) = last_term.as_ref() {
      debug_assert!(
        term.compare_to(last) != std::cmp::Ordering::Less,
        "boom: {term} last: {last}",
      );
    }
    *last_term = Some(BytesRef::from(term.as_byte_slice()));
    Ok(())
  }
  fn get_docs(&mut self) -> Result<&mut Disi<P>> {
    let terms_enum = self
      .terms_enum
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("terms enum is missing"))?;
    let postings_enum = terms_enum.postings_with_flags(self.postings_enum.take(), NONE as i32)?;
    self.postings_enum = Some(postings_enum);
    self
      .postings_enum
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("postings enum is missing"))
  }
}
type Disi<P> = <<<P as TermsProvider>::Terms as Terms>::TermsEnum as TermsEnum>::PostingsEnum;

pub(crate) trait TermsProvider {
  type Terms: Terms;
  fn terms(&self, field: &str) -> Result<Option<Self::Terms>>;
}

pub(crate) struct TermsProviderImpl1<'a, F> {
  pub(crate) fields: &'a F,
}
impl<'a, F> TermsProviderImpl1<'a, F> {
  pub(crate) fn new(fields: &'a F) -> Self {
    Self { fields }
  }
}
impl<F> TermsProvider for TermsProviderImpl1<'_, F>
where
  F: Fields,
{
  type Terms = F::Terms;

  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    self.fields.terms(field)
  }
}

pub struct TermsProviderImpl2<'a, L> {
  reader: &'a L,
}
impl<'a, L> TermsProviderImpl2<'a, L> {
  pub(crate) fn new(reader: &'a L) -> Self {
    Self { reader }
  }
}
impl<L> TermsProvider for TermsProviderImpl2<'_, L>
where
  L: LeafReader,
{
  type Terms = L::Terms;

  fn terms(&self, field: &str) -> Result<Option<Self::Terms>> {
    self.reader.terms(field)
  }
}

struct ResetDocValuesConsumer<'a> {
  update: &'a mut DocValuesFieldUpdatesEnum,
}
impl IntConsumer for ResetDocValuesConsumer<'_> {
  fn accept(&mut self, doc: i32) -> Result<()> {
    self.update.reset(doc)
  }
}

struct NumericDocValuesConsumer<'a> {
  update: &'a mut DocValuesFieldUpdatesEnum,
  long_value: i64,
}
impl IntConsumer for NumericDocValuesConsumer<'_> {
  fn accept(&mut self, doc: i32) -> Result<()> {
    self.update.add_value(doc, self.long_value)
  }
}

struct BinaryDocValuesConsumer<'a> {
  update: &'a mut DocValuesFieldUpdatesEnum,
  binary_value: Option<&'a std::borrow::Cow<'a, [u8]>>,
}
impl IntConsumer for BinaryDocValuesConsumer<'_> {
  fn accept(&mut self, doc: i32) -> Result<()> {
    let binary_value = self
      .binary_value
      .ok_or_else(|| LuceneError::illegal_state("binary doc values update has no value"))?;
    let value = BytesRef {
      bytes: binary_value.as_ref(),
      offset: 0,
      length: binary_value.len(),
    };
    self.update.add_byte_ref(doc, &value)
  }
}
impl AsRef<FrozenBufferedUpdates> for FrozenBufferedUpdates {
  fn as_ref(&self) -> &FrozenBufferedUpdates {
    self
  }
}

use crate::core::search::weight::Weight;
