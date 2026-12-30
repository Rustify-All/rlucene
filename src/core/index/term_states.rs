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
pub(crate) use crate::core::codecs::block_term_state::TermStateEnum;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::{LRTermsEnum, LeafReader};
use crate::core::index::leaf_reader_context::{LeafReaderContext, TopParentMeta};
use crate::core::index::term::Term;
use crate::core::index::term_state::TermState;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::array_util::ArrayUtil;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::io_boolean_supplier::IOBooleanSupplier;
use crate::core::util::ram_usage_estimator::size_of_slice;
use std::fmt::{Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, OnceLock};

static EMPTY_TERM_STATE: LazyLock<Arc<TermStateEnum>> =
  LazyLock::new(|| Arc::new(EmptyTermState.into()));

/// Experimental per-leaf state for a single term. Each state must describe that term in
/// the corresponding leaf of the same top-level reader context.
///
/// An `Arc<TermStates>` can share lazy lookups. Each leaf publishes its own result, including
/// a confirmed miss. An I/O error does not publish a result, so a later lookup can retry.
/// Explicit registration, statistics updates and clearing require exclusive access.
#[derive(Default)]
pub struct TermStates {
  identity: Identity,
  // Keep only the identity so cached states do not keep the index reader alive.
  pub(crate) top_reader_context_identity: Identity,
  states: smallvec::SmallVec<OnceLock<Arc<TermStateEnum>>, 1>,
  term: Option<Arc<Term>>,
  doc_freq: i32,
  total_term_freq: i64,
}
impl TermStates {
  /// Allocates one slot per leaf of a top-level context. With `Some(term)`,
  /// lookups are lazy and aggregate statistics are unavailable.
  pub fn with_term<IRC>(term: Option<Arc<Term>>, context: &IRC) -> Result<Self>
  where
    IRC: IndexReaderContext,
  {
    debug_assert!(context.base().is_top_level);
    let num_leaves = context.leaves()?.len();
    let mut states = smallvec::SmallVec::with_capacity(num_leaves);
    for _ in 0..num_leaves {
      states.push(OnceLock::new())
    }
    Ok(TermStates {
      identity: Identity::new(),
      top_reader_context_identity: context.base().identity.clone(),
      doc_freq: 0,
      total_term_freq: 0,
      states,
      term,
    })
  }
  /// Creates empty slots for explicit registration in a top-level reader context.
  pub fn new<IRC>(context: &IRC) -> Result<Self>
  where
    IRC: IndexReaderContext,
  {
    Self::with_term(None, context)
  }

  /// Checks whether these states belong to the supplied top-level reader
  /// context. Primarily intended for internal assertions.
  pub fn was_built_for(&self, meta: &TopParentMeta) -> bool {
    self.was_built_for_id(&meta.id)
  }
  pub fn was_built_for_id(&self, id: &Identity) -> bool {
    self.top_reader_context_identity.eq(id)
  }
  /// Initializes the top-level context’s slots with one leaf state and its frequencies.
  pub fn with_state_and_stats<IRC>(
    context: &IRC,
    state: TermStateEnum,
    ord: usize,
    doc_freq: i32,
    total_term_freq: i64,
  ) -> Result<Self>
  where
    IRC: IndexReaderContext,
  {
    let mut ts = TermStates::new(context)?;
    ts.register_with_stats(state, ord, doc_freq, total_term_freq);
    Ok(ts)
  }

  /// Clears leaf states, cached misses and frequency totals. The reader identity and any
  /// term retained for lazy lookups stay in place.
  pub fn clear(&mut self) {
    self.doc_freq = 0;
    self.total_term_freq = 0;
    for slot in self.states.iter_mut() {
      slot.take();
    }
  }

  /// Rebinds a cleared state to a new top-level reader and resizes its leaf slots. Existing
  /// slots are reused, so the caller must clear them first.
  pub(crate) fn rebind_cleared<IRC>(&mut self, context: &IRC) -> Result<()>
  where
    IRC: IndexReaderContext,
  {
    debug_assert!(context.base().is_top_level);
    let num_leaves = context.leaves()?.len();
    self.states.resize_with(num_leaves, OnceLock::new);
    self.top_reader_context_identity = context.base().identity.clone();
    Ok(())
  }

  /// Registers a term state under the ordinal from its leaf context and adds
  /// this leaf's document and total term frequencies to the running totals.
  pub fn register_with_stats(
    &mut self,
    state: TermStateEnum,
    ord: usize,
    doc_freq: i32,
    total_term_freq: i64,
  ) {
    self.register(state, ord);
    self.accumulate_statistics(doc_freq, total_term_freq);
  }
  /// Expert: Registers and associates a [`TermState`] with a leaf ordinal.
  /// The leaf ordinal should be derived from an [`IndexReaderContext`]'s leaf ord.
  /// Unlike [`Self::register_with_stats`], this leaves the statistics unchanged.
  pub fn register<T>(&mut self, state: T, ord: usize)
  where
    T: Into<Arc<TermStateEnum>>,
  {
    debug_assert!(ord < self.states.len(), "ord {} out of bounds", ord);
    debug_assert!(
      self.states[ord].get().is_none(),
      "state for ord: {ord} already registered"
    );
    self.states[ord] = OnceLock::from(state.into());
  }
  /// Adds this leaf’s nonnegative frequencies to the totals using wrapping arithmetic.
  /// The total term frequency must be at least the document frequency.
  pub fn accumulate_statistics(&mut self, doc_freq: i32, total_term_freq: i64) {
    debug_assert!(doc_freq >= 0);
    debug_assert!(total_term_freq >= 0);
    debug_assert!(
      (doc_freq as i64) <= total_term_freq,
      "doc_freq must not exceed total_term_freq"
    );
    self.doc_freq = self.doc_freq.wrapping_add(doc_freq);
    self.total_term_freq = self.total_term_freq.wrapping_add(total_term_freq);
  }
  /// Prepares the term lookup for leaf `ctx`. Cheap checks can establish that
  /// the term is absent and return `Ok(None)` immediately. Otherwise,
  /// [`Self::resolve`] may still return `Ok(None)` after completing the lookup.
  ///
  /// Preparing a lookup can schedule background I/O. Collect [`PrepareState`]
  /// values for all the required terms before resolving them so the reads can
  /// proceed in parallel.
  pub fn get<LR>(
    &self,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<PrepareState<LRTermsEnum<LR>>>>
  where
    LR: LeafReader,
  {
    let ctx_ord = ctx.ord;
    let Some(state_slot) = self.states.get(ctx_ord) else {
      return Err(LuceneError::illegal_argument(format!(
        "leaf ordinal {ctx_ord} is out of bounds for {} states",
        self.states.len()
      )));
    };

    let Some(term) = self.term.as_ref() else {
      return Ok(if state_slot.get().is_none() {
        None
      } else {
        Some(PrepareState::Ready(ctx_ord))
      });
    };

    let Some(state) = state_slot.get() else {
      let Some(terms) = ctx.reader().terms(term.field())? else {
        // Another reader may have published the same immutable leaf result.
        let _ = state_slot.set(Arc::clone(&EMPTY_TERM_STATE));
        return Ok(None);
      };

      let mut iterator = terms.iterator();
      #[allow(
        clippy::question_mark,
        reason = "Borrow the cursor in place until seek preparation succeeds."
      )]
      let te = match iterator {
        Ok(ref mut te) => te,
        Err(error) => return Err(error),
      };
      let Some(seek) = te.prepare_seek_exact(term.bytes())? else {
        // Another reader may have published the same immutable leaf result.
        let _ = state_slot.set(Arc::clone(&EMPTY_TERM_STATE));
        return Ok(None);
      };
      let term = term.clone();
      return match iterator {
        Ok(te) => Ok(Some(PrepareState::Pending(term, ctx_ord, te, seek))),
        Err(error) => Err(error),
      };
    };
    if matches!(state.as_ref(), TermStateEnum::Empty(_)) {
      Ok(None)
    } else {
      Ok(Some(PrepareState::Ready(ctx_ord)))
    }
  }
  /// Resolves a prepared lookup to a state borrowed from this [`TermStates`].
  /// Call `.cloned()` on the returned `Option` to hold the `Arc` independently.
  pub fn resolve<TE>(&self, state: &mut PrepareState<TE>) -> Result<Option<&Arc<TermStateEnum>>>
  where
    TE: TermsEnum,
  {
    match state {
      PrepareState::Ready(ord) => self.states.get(*ord).map(|slot| slot.get()).ok_or_else(|| {
        LuceneError::illegal_argument(format!(
          "leaf ordinal {ord} is out of bounds for {} states",
          self.states.len()
        ))
      }),

      PrepareState::Pending(term, ord, te, seek) => {
        let state_count = self.states.len();
        let state_slot = self.states.get(*ord).ok_or_else(|| {
          LuceneError::illegal_argument(format!(
            "leaf ordinal {ord} is out of bounds for {state_count} states"
          ))
        })?;
        let state = if let Some(state) = state_slot.get() {
          state
        } else {
          let state = if seek.get(te, term.bytes())? {
            Arc::new(te.term_state()?)
          } else {
            Arc::clone(&EMPTY_TERM_STATE)
          };
          // Publish only after successful I/O. A competing lookup may finish first;
          // all callers below use the state retained in this leaf's shared slot.
          let _ = state_slot.set(state);
          state_slot
            .get()
            .ok_or_else(|| LuceneError::illegal_state("resolved term state is missing"))?
        };
        if matches!(state.as_ref(), TermStateEnum::Empty(_)) {
          Ok(None)
        } else {
          Ok(Some(state))
        }
      },
    }
  }

  /// Returns the document frequency accumulated by [`Self::register_with_stats`]
  /// and [`Self::accumulate_statistics`]. Returns an `IllegalState` error
  /// when [`build`] was called with `needs_stats = false`.
  pub fn doc_freq(&self) -> Result<i32> {
    if self.term.is_some() {
      return Err(LuceneError::illegal_state(
        "Cannot call docFreq() when needsStats=false",
      ));
    }
    Ok(self.doc_freq)
  }
  /// Returns the total term frequency accumulated by [`Self::register_with_stats`]
  /// and [`Self::accumulate_statistics`]. Returns an `IllegalState` error
  /// when [`build`] was called with `needs_stats = false`.
  pub fn total_term_freq(&self) -> Result<i64> {
    if self.term.is_some() {
      return Err(LuceneError::illegal_state(
        "Cannot call totalTermFreq() when needsStats=false",
      ));
    }
    Ok(self.total_term_freq)
  }
}
impl Display for TermStates {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    writeln!(f, "TermStates")?;
    for state in self.states.iter() {
      writeln!(
        f,
        "  state={}",
        match state.get() {
          None => "null".to_string(),
          Some(s) => format!("{}", s),
        }
      )?;
    }
    Ok(())
  }
}
impl PartialEq for TermStates {
  fn eq(&self, other: &Self) -> bool {
    self.identity == other.identity
  }
}

impl Eq for TermStates {}

impl Hash for TermStates {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.identity.hash(state);
  }
}

impl Accountable for TermStates {
  fn ram_bytes_used(&self) -> Result<i64> {
    let mut size = size_of_slice(&self.states);
    for state in self.states.iter().filter_map(OnceLock::get) {
      size = size.saturating_add(std::mem::size_of_val(state.as_ref()) as i64);
    }
    if let Some(term) = self.term.as_ref() {
      size = size
        .saturating_add(std::mem::size_of_val(term.as_ref()) as i64)
        .saturating_add(term.ram_bytes_used()?);
    }
    Ok(size)
  }
}

#[derive(Clone)]
pub struct EmptyTermState;

impl Display for EmptyTermState {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    write!(f, "TermState")
  }
}

impl TermState for EmptyTermState {
  fn copy_from(&mut self, _other: &Self) -> Result<()> {
    Ok(())
  }
}

pub enum PrepareState<TE: TermsEnum> {
  Ready(usize),
  Pending(Arc<Term>, usize, TE, TE::PreparedSeek<Vec<u8>>),
}

/// Looks up a term in the searcher's top-level reader context. Each matching
/// leaf's state is stored at its ordinal. With `needs_stats = true`, visit
/// every leaf up front and accumulate term statistics. Otherwise, defer the
/// lookups until [`TermStates::get`] is called.
pub fn build<IRC, T, SIM>(
  index_searcher: &IndexSearcher<IRC, SIM>,
  term: T,
  needs_stats: bool,
) -> Result<TermStates>
where
  SIM: Similarity,
  IRC: IndexReaderContext,
  T: Into<Arc<Term>>,
{
  let term = term.into();
  if needs_stats {
    build_with_stats(index_searcher, &term)
  } else {
    TermStates::with_term(Some(term), index_searcher.get_top_reader_context())
  }
}

/// Builds all leaf statistics without retaining the term after the lookup.
pub(crate) fn build_with_stats<IRC, SIM>(
  index_searcher: &IndexSearcher<IRC, SIM>,
  term: &Term,
) -> Result<TermStates>
where
  SIM: Similarity,
  IRC: IndexReaderContext,
{
  let context = index_searcher.get_top_reader_context();
  let mut per_reader_term_state = TermStates::with_term(None, context)?;

  let leaves = context.leaves()?;
  let mut pending_term_lookups = Vec::new();

  for ctx in leaves {
    let terms = ctx.reader().terms(term.field())?;
    match terms {
      None => {
        continue;
      },
      Some(t) => {
        let mut terms_enum = t.iterator()?;
        // Schedule dictionary reads before resolving any of the pending seeks.
        if let Some(seek) = terms_enum.prepare_seek_exact(term.bytes())? {
          if pending_term_lookups.capacity() == 0 {
            pending_term_lookups.reserve_exact(leaves.len());
          }
          let ord = ctx.ord;
          if pending_term_lookups.len() <= ord {
            ArrayUtil::grow_with(&mut pending_term_lookups, ord + 1, || None)?;
          }
          pending_term_lookups[ord] = Some((terms_enum, Some(seek)));
        }
      },
    }
  }

  for (ord, pending) in pending_term_lookups.iter_mut().enumerate() {
    if let Some((terms_enum, seek)) = pending {
      // Take only the prepared seek. The cursor stays in its slot through the lookup
      // and statistics collection, then the slot is cleared.
      if let Some(seek) = seek.take()
        && seek.get(terms_enum, term.bytes())?
      {
        per_reader_term_state.register_with_stats(
          terms_enum.term_state()?,
          ord,
          terms_enum.doc_freq()?,
          terms_enum.total_term_freq()?,
        );
      }
      *pending = None;
    }
  }
  Ok(per_reader_term_state)
}
