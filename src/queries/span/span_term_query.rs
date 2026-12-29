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

use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::reader_util::ReaderUtil;
use crate::core::index::term::Term;
use crate::core::index::term_states::{TermStates, build, build_with_stats};
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::query::{QueryBase, QueryRef};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use crate::queries::span::span_query::SpanQuery;
use crate::queries::span::span_weight::{Postings, SpanWeight, SpanWeightBase};
use crate::queries::span::term_spans::TermSpans;
use std::collections::BTreeMap;
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Matches spans containing a term. This should not be used for terms indexed
/// at position `i32::MAX`.
#[derive(Clone)]
pub struct SpanTermQuery {
  id: Identity,
  term: Arc<Term>,
  term_states: Option<Arc<TermStates>>,
}

impl SpanTermQuery {
  /// Constructs a query matching the named term's spans.
  pub fn new<T: Into<Arc<Term>>>(term: T) -> Self {
    Self::with_term_states(term, None)
  }

  /// **Expert** Matches the spans of `term` using the supplied [`TermStates`]
  /// if they were built for the searcher's top-level reader.
  pub fn with_term_states<T: Into<Arc<Term>>>(
    term: T,
    term_states: Option<Arc<TermStates>>,
  ) -> Self {
    Self {
      id: Identity::new(),
      term: term.into(),
      term_states,
    }
  }

  /// Returns the term whose spans are matched.
  pub fn get_term(&self) -> &Term {
    &self.term
  }

  /// Returns the [`TermStates`] supplied to the constructor, or `None` if omitted.
  ///
  /// This API is experimental.
  pub fn get_term_states(&self) -> Option<&TermStates> {
    self.term_states.as_deref()
  }
}

impl SpanQuery for SpanTermQuery {
  fn get_field(&self) -> Option<&str> {
    Some(self.term.field())
  }
}

impl QueryBase for SpanTermQuery {
  type Weight<IRC, SIM>
    = SpanWeight<SpanTermWeight, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn create_weight<IRC, SIM>(
    self,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let top_context = searcher.get_top_reader_context();
    let context = match &self.term_states {
      Some(states) if states.was_built_for_id(&top_context.base().identity) => Arc::clone(states),
      _ => Arc::new(if score_mode.needs_scores() {
        build_with_stats(searcher, &self.term)?
      } else {
        build(searcher, Arc::clone(&self.term), false)?
      }),
    };
    let terms = score_mode
      .needs_scores()
      .then(|| BTreeMap::from([(Arc::clone(&self.term), Arc::clone(&context))]));
    SpanTermWeight::new(self, context, searcher, terms.as_ref(), boost)
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(self.term.field()) {
      visitor.consume_terms(self.into(), std::slice::from_ref(self.term.as_ref()))?;
    }
    Ok(())
  }

  fn to_string(&self, field: &str) -> Result<String> {
    if self.term.field() == field {
      Ok(self.term.text()?.into_owned())
    } else {
      Ok(self.term.to_string())
    }
  }
}

/// Creates scorer instances for a [`SpanTermQuery`].
///
/// This API is for internal use.
pub struct SpanTermWeight {
  query: SpanTermQuery,
  term_states: Arc<TermStates>,
}

impl SpanTermWeight {
  fn new<IRC, SIM>(
    query: SpanTermQuery,
    term_states: Arc<TermStates>,
    searcher: &IndexSearcher<IRC, SIM>,
    terms: Option<&BTreeMap<Arc<Term>, Arc<TermStates>>>,
    boost: f32,
  ) -> Result<SpanWeight<Self, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
  {
    SpanWeight::new(Self { query, term_states }, searcher, terms, boost)
  }
}

impl SpanWeightBase for SpanTermWeight {
  type Spans<LR: LeafReader> = TermSpans<LRPosting<LR>>;

  fn get_field(&self) -> Option<&str> {
    self.query.get_field()
  }

  fn is_cacheable<LR: LeafReader>(&self, _context: &LeafReaderContext<LR>) -> Result<bool> {
    Ok(true)
  }

  fn extract_term_states(&self, contexts: &mut BTreeMap<Arc<Term>, Arc<TermStates>>) {
    contexts.insert(Arc::clone(&self.query.term), Arc::clone(&self.term_states));
  }

  fn get_spans<LR: LeafReader>(
    &self,
    context: &LeafReaderContext<LR>,
    required_postings: Postings,
  ) -> Result<Option<Self::Spans<LR>>> {
    debug_assert!(
      self
        .term_states
        .was_built_for(ReaderUtil::get_top_level_context(context)),
      "The top-reader used to create Weight is not the same as the current reader's top-reader"
    );
    let term = &self.query.term;
    let state = match self.term_states.get(context)? {
      Some(mut supplier) => self.term_states.resolve(&mut supplier)?,
      None => None,
    };
    // No term state means the term is absent from this reader.
    let Some(state) = state else {
      debug_assert!(
        LeafReader::doc_freq(context.reader(), term)? == 0,
        "no termstate found but term exists in reader term={term}"
      );
      return Ok(None);
    };

    let Some(terms) = context.reader().terms(term.field())? else {
      return Ok(None);
    };
    if !terms.has_positions() {
      return Err(LuceneError::illegal_state(format!(
        "field \"{}\" was indexed without position data; cannot run SpanTermQuery (term={})",
        term.field(),
        term.text()?
      )));
    }

    let mut terms_enum = terms.iterator()?;
    terms_enum.seek_exact_with_state(term.bytes(), state.as_ref())?;
    let postings =
      terms_enum.postings_with_flags(None, required_postings.get_required_postings())?;
    let positions_cost = term_positions_cost(&mut terms_enum)? * PHRASE_TO_SPAN_TERM_POSITIONS_COST;
    Ok(Some(TermSpans::new(
      postings,
      Arc::clone(term),
      positions_cost,
    )))
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.query).into()
  }
}

/// Estimated relative cost of reading term positions in a SpanNearQuery instead of a PhraseQuery.
const PHRASE_TO_SPAN_TERM_POSITIONS_COST: f32 = 4.0;

const TERM_POSNS_SEEK_OPS_PER_DOC: i32 = 128;
const TERM_OPS_PER_POS: i32 = 7;

/// Estimates the number of simple operations needed to process all occurrences
/// of the term at which `terms_enum` is positioned in a document containing it.
///
/// This copies [`term_positions_cost`](crate::core::search::phrase_query::term_positions_cost)
/// from `PhraseQuery`.
/// TODO: Share that helper and its two constants when consolidating the
/// span and phrase position cost estimates.
fn term_positions_cost<TE: TermsEnum>(terms_enum: &mut TE) -> Result<f32> {
  let doc_freq = terms_enum.doc_freq()?;
  debug_assert!(doc_freq > 0);
  let total_term_freq = terms_enum.total_term_freq()?;
  debug_assert!(total_term_freq > 0);
  let expected_occurrences_in_matching_doc = total_term_freq as f32 / doc_freq as f32;
  Ok(
    TERM_POSNS_SEEK_OPS_PER_DOC as f32
      + expected_occurrences_in_matching_doc * TERM_OPS_PER_POS as f32,
  )
}

impl Hash for SpanTermQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.term.hash(state);
  }
}

impl PartialEq for SpanTermQuery {
  fn eq(&self, other: &Self) -> bool {
    self.term == other.term
  }
}

impl Eq for SpanTermQuery {}

impl Debug for SpanTermQuery {
  fn fmt(&self, fmt: &mut Formatter<'_>) -> std::fmt::Result {
    fmt.write_str(&self.to_string("").map_err(|_| std::fmt::Error)?)
  }
}

impl HasIdentity for SpanTermQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for SpanTermQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
