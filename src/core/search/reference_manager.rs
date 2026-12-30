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
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use parking_lot::{ReentrantMutex, ReentrantMutexGuard, RwLock};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

const REFERENCE_MANAGER_IS_CLOSED_MSG: &str = "this ReferenceManager is closed";

pub type RefreshListenerArc = Arc<dyn RefreshListener>;

/// Shares a current `G` across threads and can replace it during refresh.
/// An `Arc` keeps the handle alive. The implementation `B` separately manages
/// references to the underlying resource, so each [`Self::acquire`] must have a
/// matching [`Self::release`]. The resource can outlive a refresh or closure of
/// the manager while clients still hold acquired references.
///
/// The concrete implementation decides when a refresh is needed. This API is experimental.
pub struct ReferenceManager<G, B> {
  current: RwLock<Option<Arc<G>>>,
  reference_lock: ReentrantMutex<()>,
  refresh_lock: ReentrantMutex<()>,
  refresh_listeners: RwLock<Vec<RefreshListenerArc>>,
  base: B,
}

impl<G, B> ReferenceManager<G, B> {
  pub(crate) fn new(current: G, base: B) -> Self {
    Self {
      current: RwLock::new(Some(Arc::new(current))),
      reference_lock: ReentrantMutex::new(()),
      refresh_lock: ReentrantMutex::new(()),
      refresh_listeners: RwLock::new(Vec::new()),
      base,
    }
  }
}

impl<G, B> ReferenceManager<G, B>
where
  B: ReferenceManagerBase<G>,
{
  fn ensure_open(&self) -> Result<()> {
    if self.current.read().is_none() {
      return Err(LuceneError::already_closed(
        REFERENCE_MANAGER_IS_CLOSED_MSG.to_string(),
      ));
    }
    Ok(())
  }

  fn swap_reference(&self, new_reference: Option<Arc<G>>) -> Result<()> {
    let _reference_lock = self.reference_lock.lock();
    let old_reference = {
      let mut current = self.current.write();
      let old_reference = current
        .take()
        .ok_or_else(|| LuceneError::already_closed(REFERENCE_MANAGER_IS_CLOSED_MSG.to_string()))?;
      *current = new_reference;
      old_reference
    };
    self.release(old_reference)
  }

  /// Acquires the current handle and increments the managed reference count.
  /// Call [`Self::release`] exactly once for each successful acquisition, including
  /// on error paths. Cloning or dropping the `Arc` alone does not adjust that count.
  /// Stop using the handle after release.
  ///
  /// Returns an already-closed error after closure, or an illegal-state error
  /// if the same handle remains current with a zero reference count.
  pub fn acquire(&self) -> Result<Arc<G>> {
    loop {
      let reference =
        self.current.read().as_ref().cloned().ok_or_else(|| {
          LuceneError::already_closed(REFERENCE_MANAGER_IS_CLOSED_MSG.to_string())
        })?;
      if self.base.try_inc_ref(reference.as_ref())? {
        return Ok(reference);
      }
      if self.base.get_ref_count(reference.as_ref()) == 0
        && self
          .current
          .read()
          .as_ref()
          .is_some_and(|current| Arc::ptr_eq(current, &reference))
      {
        // The manager installs a replacement before releasing its old
        // reference. If the same handle is still current with a zero count,
        // retrying cannot succeed. An unmatched external release can leave
        // the manager in this state.
        return Err(LuceneError::illegal_state(
          "The managed reference has already closed - this is likely a bug when the reference count is modified outside of the ReferenceManager",
        ));
      }
    }
  }

  /// Prevents new acquisitions and releases the manager’s current reference.
  /// Clients can keep using previously acquired handles until they release them.
  /// After clearing the current handle, subsequent calls have no effect, even if
  /// releasing the reference or the after-close hook returned an error.
  pub fn close(&self) -> Result<()> {
    let _reference_lock = self.reference_lock.lock();
    if self.current.read().is_some() {
      // Only the call that clears the current handle releases it and runs cleanup.
      self.swap_reference(None)?;
      self.base.after_close()?;
    }
    Ok(())
  }

  fn do_maybe_refresh(&self, _refresh_guard: &ReentrantMutexGuard<'_, ()>) -> Result<()> {
    // Both callers hold the refresh lock. Borrow their guard through the attempt.
    // Release the acquired reference before notifying listeners of the outcome.
    // Only a successful attempt and cleanup reach after_maybe_refresh.
    let reference = self.acquire()?;
    let mut refreshed = false;
    let refresh_result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      self.notify_refresh_listeners_before()?;
      if let Some(new_reference) = self.base.refresh_if_needed(reference.as_ref())? {
        let new_reference = Arc::new(new_reference);
        debug_assert!(
          !Arc::ptr_eq(&new_reference, &reference),
          "refresh_if_needed should return None if refresh wasn't needed"
        );
        let swap_result = catch_unwind(AssertUnwindSafe(|| {
          self.swap_reference(Some(new_reference.clone()))
        }));
        if !matches!(&swap_result, Ok(Ok(()))) {
          self.release(new_reference)?;
        }
        unwrap_caught_result!(swap_result)?;
        refreshed = true;
      }
      Ok(())
    }));

    let finally_result = (|| -> Result<()> {
      self.release(reference)?;
      self.notify_refresh_listeners_refreshed(refreshed)
    })();
    finally_result?;

    unwrap_caught_result!(refresh_result)?;
    self.base.after_maybe_refresh()
  }

  /// Attempts a refresh without waiting for another thread to release the refresh
  /// lock. Returns `false` on contention and `true` after a successful attempt, even
  /// if the current reference was unchanged. Call periodically or use
  /// [`Self::maybe_refresh_blocking`] to wait for the lock. Propagates closure,
  /// refresh and listener errors.
  pub fn maybe_refresh(&self) -> Result<bool> {
    self.ensure_open()?;

    // Do not wait if another thread holds the refresh lock.
    let Some(refresh_lock) = self.refresh_lock.try_lock() else {
      return Ok(false);
    };
    self.do_maybe_refresh(&refresh_lock)?;
    Ok(true)
  }

  /// Waits for the refresh lock and then makes its own refresh attempt. Call
  /// periodically to make changes visible to later [`Self::acquire`] calls. Unlike
  /// [`Self::maybe_refresh`], contention does not skip the attempt. Propagates
  /// closure, refresh and listener errors.
  pub fn maybe_refresh_blocking(&self) -> Result<()> {
    self.ensure_open()?;

    // Ensure only one thread refreshes at once.
    let refresh_lock = self.refresh_lock.lock();
    self.do_maybe_refresh(&refresh_lock)
  }

  /// Releases a reference previously obtained via [`acquire`](Self::acquire).
  ///
  /// It is safe to call this after [`close`](Self::close).
  ///
  /// # Errors
  ///
  /// Returns an error if releasing the resource fails.
  pub fn release(&self, reference: Arc<G>) -> Result<()> {
    self.base.dec_ref(reference.as_ref())
  }

  fn notify_refresh_listeners_before(&self) -> Result<()> {
    let refresh_listeners = self.refresh_listeners.read().clone();
    for refresh_listener in refresh_listeners {
      refresh_listener.before_refresh()?;
    }
    Ok(())
  }

  fn notify_refresh_listeners_refreshed(&self, did_refresh: bool) -> Result<()> {
    let refresh_listeners = self.refresh_listeners.read().clone();
    for refresh_listener in refresh_listeners {
      refresh_listener.after_refresh(did_refresh)?;
    }
    Ok(())
  }

  /// Registers a listener for refresh attempts, including attempts that find no changes.
  /// Each notification pass uses a snapshot of the listeners.
  pub fn add_listener(&self, listener: RefreshListenerArc) {
    self.refresh_listeners.write().push(listener);
  }

  /// Removes the first registration pointing to the same listener allocation.
  pub fn remove_listener(&self, listener: &RefreshListenerArc) {
    let mut refresh_listeners = self.refresh_listeners.write();
    if let Some(index) = refresh_listeners
      .iter()
      .position(|current| Arc::ptr_eq(current, listener))
    {
      refresh_listeners.remove(index);
    }
  }
}

impl<G, B> Closeable for ReferenceManager<G, B>
where
  B: ReferenceManagerBase<G>,
{
  fn close(&mut self) -> Result<()> {
    ReferenceManager::close(self)
  }
}

impl<G, B> CloseableRef for ReferenceManager<G, B>
where
  B: ReferenceManagerBase<G>,
{
  fn close(&self) -> Result<()> {
    ReferenceManager::close(self)
  }
}

/// Operations supplied by a concrete [`ReferenceManager`] implementation for its managed
/// reference type.
pub trait ReferenceManagerBase<G> {
  /// Decrements reference counting on the given reference.
  ///
  /// # Errors
  ///
  /// Returns an error if reference decrement on the given resource failed.
  fn dec_ref(&self, reference: &G) -> Result<()>;

  /// Refreshes the given reference if needed. Returns `None` if no refresh was needed, otherwise
  /// a new refreshed reference.
  ///
  /// # Errors
  ///
  /// Returns an already-closed error if the reference manager has been closed, or an I/O error if
  /// the refresh operation failed.
  fn refresh_if_needed(&self, reference_to_refresh: &G) -> Result<Option<G>>;

  /// Tries to increment the managed reference count. Return `false` if the resource
  /// can no longer be acquired so the manager can retry with a replacement.
  /// Propagate errors from the underlying reference-count operation.
  fn try_inc_ref(&self, reference: &G) -> Result<bool>;

  /// Returns the current reference count of the given reference.
  fn get_ref_count(&self, reference: &G) -> i32;

  /// Runs after the manager successfully releases its reference during close.
  /// Any cleanup error is returned to the caller.
  fn after_close(&self) -> Result<()> {
    Ok(())
  }

  /// Runs after a successful refresh attempt and its cleanup, even if no replacement
  /// was needed. Any error is returned to the caller.
  fn after_maybe_refresh(&self) -> Result<()> {
    Ok(())
  }
}

/// Receives notifications before and after refresh attempts.
/// See [`ReferenceManager::add_listener`].
pub trait RefreshListener: Send + Sync {
  /// Called right before a refresh attempt starts.
  fn before_refresh(&self) -> Result<()>;

  /// Called after releasing the handle acquired for the attempt. `did_refresh`
  /// is true if the swap completed successfully. Another refresh or a concurrent
  /// close may change what a later [`ReferenceManager::acquire`] observes.
  fn after_refresh(&self, did_refresh: bool) -> Result<()>;
}
