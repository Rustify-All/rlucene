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
use crate::core::index::documents_writer_per_thread::FlushedSegment;
use crate::core::index::frozen_buffered_updates::FrozenBufferedUpdates;
use crate::core::index::index_reader::Identity;
use crate::core::store::directory::Directory;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use parking_lot::{Mutex, ReentrantMutex};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicI32, Ordering};

/// Internal queue that publishes completed flushes in ticket order.
pub(crate) struct DocumentsWriterFlushQueue<D>
where
  D: Directory,
{
  pub(crate) inner: Mutex<Inner<D>>,
  // Track tickets separately because the count exists before the ticket is constructed, so the
  // queue length would not reflect it.
  ticket_count: AtomicI32,
  purge_lock: ReentrantMutex<()>,
}
pub(crate) struct Inner<D>
where
  D: Directory,
{
  pub(crate) queue: VecDeque<Identity>,
  pub(crate) value: HashMap<Identity, FlushTicket<D>>,
}
impl<D> DocumentsWriterFlushQueue<D>
where
  D: Directory,
{
  pub(crate) fn new() -> Self {
    DocumentsWriterFlushQueue {
      inner: Mutex::new(Inner {
        queue: VecDeque::new(),
        value: HashMap::new(),
      }),
      ticket_count: AtomicI32::new(0),
      purge_lock: ReentrantMutex::new(()),
    }
  }
  pub(crate) fn add_ticket<F>(&self, ticket_supplier: F) -> Result<Option<Identity>>
  where
    F: FnOnce() -> Result<Option<FlushTicket<D>>>,
  {
    // Increment before freezing removes changes from the global buffer. Otherwise
    // any_changes could miss them before the new ticket reaches the queue.
    let mut inner = self.inner.lock();
    self.inc_tickets();
    let mut success = false;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
      let ticket_opt = ticket_supplier()?;
      if let Some(ticket) = ticket_opt {
        let id = Identity::new();
        inner.queue.push_back(id.clone());
        inner.value.insert(id.clone(), ticket);
        success = true;
        Ok(Some(id))
      } else {
        // An empty freeze needs no ticket. Undo the increment here and on errors or panics.
        Ok(None)
      }
    }));
    if !success {
      self.dec_tickets();
    }
    unwrap_caught_result!(result)
  }
  fn inc_tickets(&self) {
    // Use the count after the increment for the assertion.
    let new_count = self.ticket_count.fetch_add(1, Ordering::SeqCst) + 1;
    debug_assert!(new_count > 0);
  }

  fn dec_tickets(&self) {
    let new_count = self.ticket_count.fetch_sub(1, Ordering::SeqCst) - 1;
    debug_assert!(new_count >= 0);
  }

  pub(crate) fn add_segment(
    &self,
    ticket_index: &Identity,
    segment: FlushedSegment<D>,
  ) -> Result<()> {
    let mut inner = self.inner.lock();
    let ticket = inner
      .value
      .get_mut(ticket_index)
      .ok_or_else(|| LuceneError::illegal_state("could not get ticket"))?;
    debug_assert!(ticket.has_segment);
    // The segment is written outside this lock. Attach it to its reserved ticket
    // once the flush completes, even if earlier tickets are still pending.
    ticket.set_segment(segment);
    Ok(())
  }
  pub(crate) fn mark_ticket_failed(&self, ticket_idx: Identity) -> Result<()> {
    let mut inner = self.inner.lock();
    let ticket = inner
      .value
      .get_mut(&ticket_idx)
      .ok_or_else(|| LuceneError::illegal_state("could not get ticket"))?;
    debug_assert!(ticket.has_segment);
    // Make the ticket publishable without a segment. Its frozen updates still
    // belong in the stream, and later tickets must not be blocked by this failure.
    ticket.set_failed();
    Ok(())
  }

  pub(crate) fn has_tickets(&self) -> bool {
    let count = self.ticket_count.load(Ordering::SeqCst);
    debug_assert!(count >= 0, "ticket_count should be >= 0 but was: {count}");
    count != 0
  }
  fn inner_purge<F>(&self, consumer: F) -> Result<()>
  where
    F: Fn(FlushTicket<D>) -> Result<()>,
  {
    debug_assert!(self.purge_lock.is_owned_by_current_thread());
    loop {
      let publishable = {
        let mut inner = self.inner.lock();
        let Inner { queue, value } = &mut *inner;
        match queue.front() {
          None => None,
          Some(id) => {
            let ticket = value.get(id).ok_or_else(|| {
              LuceneError::illegal_state("id in inner.queue but not in inner.value")
            })?;
            // Remove the ready head's payload under the queue lock. Leave its ID at the
            // front until the consumer finishes, preserving the publication order.
            if ticket.can_publish() {
              let (id, head) = value.remove_entry(id).ok_or_else(|| {
                LuceneError::illegal_state("flush ticket is missing from the value map")
              })?;
              Some((id, head))
            } else {
              None
            }
          },
        }
      };
      if let Some((id, head)) = publishable {
        // Publish outside the queue lock while retaining the purge lock. The consumer
        // can wait on the writer or buffered updates without preventing new tickets
        // from being appended. A full flush forces a purge to collect remaining work.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| consumer(head)));
        {
          // Retire the published ticket even if the consumer failed or panicked.
          let mut inner = self.inner.lock();
          let polled = inner
            .queue
            .pop_front()
            .ok_or_else(|| LuceneError::illegal_state("published flush queue is empty"))?;
          self.dec_tickets();
          // The purge lock excludes other consumers, so the head must still have the same ID.
          debug_assert!(polled == id);
        }
        unwrap_caught_result!(result)?;
      } else {
        break;
      }
    }
    Ok(())
  }
  pub(crate) fn force_purge<F>(&self, consumer: F) -> Result<()>
  where
    F: Fn(FlushTicket<D>) -> Result<()>,
  {
    let _purge_guard = self.purge_lock.lock();
    self.inner_purge(consumer)
  }

  pub(crate) fn try_purge<F>(&self, consumer: F) -> Result<()>
  where
    F: Fn(FlushTicket<D>) -> Result<()>,
  {
    if let Some(_purge_guard) = self.purge_lock.try_lock() {
      self.inner_purge(consumer)?;
    }
    Ok(())
  }

  pub(crate) fn get_ticket_count(&self) -> i32 {
    self.ticket_count.load(Ordering::SeqCst)
  }
}

pub(crate) struct FlushTicket<D>
where
  D: Directory,
{
  frozen_updates: Option<FrozenBufferedUpdates>,
  has_segment: bool,
  segment: Option<FlushedSegment<D>>,
  failed: bool,
  published: bool,
}
impl<D> FlushTicket<D>
where
  D: Directory,
{
  pub(crate) fn new(frozen_updates: Option<FrozenBufferedUpdates>, has_segment: bool) -> Self {
    FlushTicket {
      frozen_updates,
      has_segment,
      segment: None,
      failed: false,
      published: false,
    }
  }
  pub(crate) fn can_publish(&self) -> bool {
    !self.has_segment || self.segment.is_some() || self.failed
  }

  pub(crate) fn mark_published(&mut self) {
    debug_assert!(
      !self.published,
      "ticket was already published - can not publish twice"
    );
    self.published = true;
  }

  fn set_segment(&mut self, segment: FlushedSegment<D>) {
    debug_assert!(!self.failed, "cannot set segment on a failed ticket");
    self.segment = Some(segment);
  }

  fn set_failed(&mut self) {
    debug_assert!(self.segment.is_none());
    self.failed = true;
  }
  /// Borrows the attached segment, if present. A deletes-only ticket, a pending or
  /// failed flush, or a ticket whose segment was already taken can have no segment.
  pub(crate) fn get_flushed_segment(&self) -> Option<&FlushedSegment<D>> {
    self.segment.as_ref()
  }
  pub(crate) fn take_flushed_segment(&mut self) -> Option<FlushedSegment<D>> {
    self.segment.take()
  }
  /// Borrows the frozen global updates if the ticket still holds a packet.
  #[allow(dead_code)]
  pub(crate) fn get_frozen_updates(&self) -> Option<&FrozenBufferedUpdates> {
    self.frozen_updates.as_ref()
  }
  pub(crate) fn take_frozen_updates(&mut self) -> Option<FrozenBufferedUpdates> {
    self.frozen_updates.take()
  }
}
