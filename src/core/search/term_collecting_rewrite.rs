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
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::term::Term;
use crate::core::index::term_states::{TermStateEnum, TermStates};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::multi_term_query::{MultiTermQuery, RewriteMethod};
use crate::core::search::query::Query;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::Result;

pub trait TermCollectingRewrite: RewriteMethod {
  type B;
  /// Return a suitable builder for the top-level [`Query`] for holding all expanded terms.
  fn get_top_level_builder(&self) -> Result<Self::B>;

  /// Finalize the creation of the query from the builder.
  fn build(&self, builder: Self::B) -> Result<Query>;

  /// Add a [`MultiTermQuery`] term to the top-level query builder.
  #[allow(dead_code)]
  fn add_clause(
    &self,
    top_level: &mut Self::B,
    term: Term,
    doc_count: i32,
    boost: f32,
  ) -> Result<()> {
    self.add_clause_with_states(top_level, term, doc_count, boost, None)
  }

  fn add_clause_with_states(
    &self,
    top_level: &mut Self::B,
    term: Term,
    doc_count: i32,
    boost: f32,
    states: Option<TermStates>,
  ) -> Result<()>;
  fn collect_terms<IRC, Q, C>(
    &self,
    top_reader_context: &IRC,
    query: &Q,
    collector: &mut C,
  ) -> Result<()>
  where
    IRC: IndexReaderContext,
    Q: MultiTermQuery,
    C: TermCollector,
  {
    let mut bytes = BytesRef::<Vec<u8>>::new();
    let leaves = top_reader_context.leaves()?;
    let terms = RewriteTermsSource {
      rewrite: self,
      query,
    };
    let mut hooks = RewriteHooks {
      collector,
      top_reader_context,
    };
    #[cfg(test)]
    let terms: &dyn RewriteTermsFactory<IRC::LeafReader, Q> = &terms;
    #[cfg(not(test))]
    let terms = &terms;
    #[cfg(test)]
    let hooks: &mut dyn RewriteCollectorHooks<IRC::LeafReader, Q> = &mut hooks;
    #[cfg(not(test))]
    let hooks = &mut hooks;
    collect_terms_from_leaves(leaves, &mut bytes, terms, hooks)
  }
}

// Query and leaf types determine the actual cursor. The other types can share this loop.
type RewriteTermsEnum<'a, LR, Q> = <Q as MultiTermQuery>::TermsEnum<&'a <LR as LeafReader>::Terms>;

trait RewriteTermsFactory<LR: LeafReader, Q: MultiTermQuery> {
  fn field(&self) -> &str;
  fn open<'a>(&self, terms: &'a LR::Terms) -> Result<RewriteTermsEnum<'a, LR, Q>>;
}

struct RewriteTermsSource<'a, R: ?Sized, Q> {
  rewrite: &'a R,
  query: &'a Q,
}

impl<LR, R, Q> RewriteTermsFactory<LR, Q> for RewriteTermsSource<'_, R, Q>
where
  LR: LeafReader,
  R: RewriteMethod + ?Sized,
  Q: MultiTermQuery,
{
  #[inline]
  fn field(&self) -> &str {
    self.query.get_field()
  }

  #[inline]
  fn open<'a>(&self, terms: &'a LR::Terms) -> Result<RewriteTermsEnum<'a, LR, Q>> {
    self.rewrite.get_terms_enum(self.query, terms)
  }
}

trait RewriteCollectorHooks<LR: LeafReader, Q: MultiTermQuery> {
  fn set_reader_context(&mut self, context: &LeafReaderContext<LR>) -> Result<()>;
  fn set_next_enum(&mut self, terms_enum: &mut RewriteTermsEnum<'_, LR, Q>) -> Result<()>;
  fn collect(
    &mut self,
    bytes: &BytesRef<Vec<u8>>,
    terms_enum: &mut RewriteTermsEnum<'_, LR, Q>,
  ) -> Result<bool>;
}

struct RewriteHooks<'a, IRC, C> {
  collector: &'a mut C,
  top_reader_context: &'a IRC,
}

impl<IRC, C, Q> RewriteCollectorHooks<IRC::LeafReader, Q> for RewriteHooks<'_, IRC, C>
where
  IRC: IndexReaderContext,
  C: TermCollector,
  Q: MultiTermQuery,
{
  #[inline]
  fn set_reader_context(&mut self, context: &LeafReaderContext<IRC::LeafReader>) -> Result<()> {
    self.collector.set_reader_context(context)
  }

  #[inline]
  fn set_next_enum(
    &mut self,
    terms_enum: &mut RewriteTermsEnum<'_, IRC::LeafReader, Q>,
  ) -> Result<()> {
    self.collector.set_next_enum(terms_enum)
  }

  #[inline]
  fn collect(
    &mut self,
    bytes: &BytesRef<Vec<u8>>,
    terms_enum: &mut RewriteTermsEnum<'_, IRC::LeafReader, Q>,
  ) -> Result<bool> {
    self
      .collector
      .collect(bytes, terms_enum, self.top_reader_context)
  }
}

#[cfg_attr(not(test), inline)]
fn collect_terms_from_leaves<LR, Q, F, H>(
  leaves: &[LeafReaderContext<LR>],
  bytes: &mut BytesRef<Vec<u8>>,
  terms_factory: &F,
  hooks: &mut H,
) -> Result<()>
where
  LR: LeafReader,
  Q: MultiTermQuery,
  F: RewriteTermsFactory<LR, Q> + ?Sized,
  H: RewriteCollectorHooks<LR, Q> + ?Sized,
{
  for context in leaves {
    let terms = context.reader().terms(terms_factory.field())?;
    let Some(terms) = terms else {
      // The field is absent from this leaf.
      continue;
    };

    let mut terms_enum = terms_factory.open(&terms)?;

    // TODO: Skip collector setup when the term iterator is known to be empty.
    hooks.set_reader_context(context)?;
    hooks.set_next_enum(&mut terms_enum)?;
    loop {
      match terms_enum.next()? {
        Some(next) => next.into_value().copy_or_move_into(bytes),
        None => break,
      };

      // Exhausting the iterator above only ends the current leaf.
      if !hooks.collect(bytes, &mut terms_enum)? {
        // Stop the entire collection, including all remaining leaves.
        return Ok(());
      }
    }
  }

  Ok(())
}

pub trait TermCollector {
  fn set_reader_context<LR>(&mut self, context: &LeafReaderContext<LR>) -> Result<()>
  where
    LR: LeafReader;

  /// Returns `Ok(false)` to stop collecting across all remaining leaves.
  fn collect<TE, IRC>(
    &mut self,
    bytes: &BytesRef<Vec<u8>>,
    terms_enum: &mut TE,
    top_reader_context: &IRC,
  ) -> Result<bool>
  where
    TE: TermsEnum,
    IRC: IndexReaderContext;

  /// Prepares the collector for this leaf’s iterator before its first term.
  fn set_next_enum<TE>(&mut self, terms_enum: &mut TE) -> Result<()>
  where
    TE: TermsEnum;
}

// The collectors only need these operations on their concrete term enumerator.
pub(super) trait RewriteCursor {
  fn current_boost(&self) -> Result<f32>;
  fn current_term_state(&mut self) -> Result<TermStateEnum>;
  fn current_doc_freq(&mut self) -> Result<i32>;
  fn current_total_term_freq(&mut self) -> Result<i64>;
  fn set_competitive_threshold(&mut self, boost: f32, term: &BytesRef<Vec<u8>>) -> Result<()>;
}

impl<TE: TermsEnum> RewriteCursor for TE {
  #[inline]
  fn current_boost(&self) -> Result<f32> {
    let attr = self.attributes()?;
    attr.get_boost()
  }

  #[inline]
  fn current_term_state(&mut self) -> Result<TermStateEnum> {
    self.term_state()
  }

  #[inline]
  fn current_doc_freq(&mut self) -> Result<i32> {
    self.doc_freq()
  }

  #[inline]
  fn current_total_term_freq(&mut self) -> Result<i64> {
    self.total_term_freq()
  }

  #[inline]
  fn set_competitive_threshold(&mut self, boost: f32, term: &BytesRef<Vec<u8>>) -> Result<()> {
    let mut attr = self.attributes_mut()?;
    attr.set_max_non_competitive_boost(boost)?;
    attr.set_competitive_term(Some(term.clone()))
  }
}

// Keep term-state allocation and rebinding lazy on the original reader context.
pub(super) trait RewriteTermStateContext {
  fn new_term_states(&self) -> Result<TermStates>;
  fn term_states_with_stats(
    &self,
    state: TermStateEnum,
    ord: usize,
    doc_freq: i32,
    total_term_freq: i64,
  ) -> Result<TermStates>;
  fn rebind_term_states(&self, states: &mut TermStates) -> Result<()>;
}

impl<IRC: IndexReaderContext> RewriteTermStateContext for IRC {
  #[inline]
  fn new_term_states(&self) -> Result<TermStates> {
    TermStates::new(self)
  }

  #[inline]
  fn term_states_with_stats(
    &self,
    state: TermStateEnum,
    ord: usize,
    doc_freq: i32,
    total_term_freq: i64,
  ) -> Result<TermStates> {
    TermStates::with_state_and_stats(self, state, ord, doc_freq, total_term_freq)
  }

  #[inline]
  fn rebind_term_states(&self, states: &mut TermStates) -> Result<()> {
    states.rebind_cleared(self)
  }
}
