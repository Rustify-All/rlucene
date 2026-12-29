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
use crate::core::index::BytesRef;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::term::Term;
use crate::core::index::terms::Terms;
use crate::core::search::automaton_query::AutomatonQuery;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query::{
  ConstantScoreBlendedRewrite, MultiTermQuery, MultiTermQuerySet, RewriteMethod, RewriteMethodEnum,
};
use crate::core::search::query::{Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::HasIdentity;
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{Debug, Formatter};
use std::hash::{Hash, Hasher};
/// A Query that matches documents containing terms with a specified prefix. A PrefixQuery is built
/// by QueryParser for input like `app*`.
///
/// This query uses the [`ConstantScoreBlendedRewrite`] rewrite method.
#[derive(Clone)]
pub struct PrefixQuery {
  base: AutomatonQuery,
}
impl PrefixQuery {
  pub(crate) fn get_rewrite_method(&self) -> &RewriteMethodEnum {
    self.base.get_rewrite_method()
  }

  /// Constructs a query for terms starting with `prefix`.
  ///
  /// Uses `CONSTANT_SCORE_BLENDED_REWRITE` as the default rewrite method.
  pub fn new<TermInput>(prefix: TermInput) -> Result<Self>
  where
    TermInput: Into<Term>,
  {
    let prefix = prefix.into();
    Self::with_rewrite(prefix, ConstantScoreBlendedRewrite)
  }

  /// Constructs a query for terms starting with `prefix` using a defined rewrite method.
  pub fn with_rewrite<R, TermInput>(prefix: TermInput, rewrite_method: R) -> Result<Self>
  where
    R: Into<RewriteMethodEnum>,
    TermInput: Into<Term>,
  {
    let prefix = prefix.into();
    let automaton = to_automaton(prefix.bytes())?;
    let base = AutomatonQuery::new(prefix, automaton, true, rewrite_method)?;
    Ok(Self { base })
  }
}
impl QueryBase for PrefixQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  /// Formats the prefix and trailing wildcard relative to the supplied field.
  fn to_string(&self, field: &str) -> Result<String> {
    let mut buffer = String::new();

    if self.base.get_field() != field {
      buffer.push_str(self.base.get_field());
      buffer.push(':');
    }

    {
      let text = self.base.term.text()?;
      if buffer.is_empty() {
        buffer = text.into_owned();
      } else {
        buffer.push_str(&text);
      }
    }
    buffer.push('*');
    Ok(buffer)
  }

  fn create_weight<IRC, SIM>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    _boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    Self: Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Err(LuceneError::unsupported_operation(""))
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    Self: Sized,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.base.rewrite_method.rewrite(searcher, self).map(Some)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    self.base.visit_with_query(visitor, self.into())
  }
}

impl Debug for PrefixQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self.to_string("") {
      Ok(s) => write!(f, "{}", s),
      Err(_) => Err(std::fmt::Error),
    }
  }
}

impl HasIdentity for PrefixQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl MultiTermQuery for PrefixQuery {
  fn get_field(&self) -> &str {
    self.base.get_field()
  }

  type TermsEnum<T>
    = <AutomatonQuery as MultiTermQuery>::TermsEnum<T>
  where
    T: Terms;

  fn get_terms_enum<T>(&self, terms: T) -> Result<Self::TermsEnum<T>>
  where
    T: Terms + Clone,
  {
    self.base.compiled.get_terms_enum(terms)
  }

  fn to_query(&self) -> Query {
    MultiTermQuerySet::from(self.clone()).into()
  }
}
impl Eq for PrefixQuery {}
impl PartialEq for PrefixQuery {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base && self.base.term == other.base.term
  }
}
impl Hash for PrefixQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.base.term.hash(state);
    self.base.hash(state);
  }
}
/// Build an automaton accepting all terms with the specified prefix.
pub fn to_automaton(prefix: &BytesRef<Vec<u8>>) -> Result<Automaton> {
  let num_states_and_transitions = prefix.length + 1;
  let mut automaton =
    Automaton::with_capacity(num_states_and_transitions, num_states_and_transitions);

  let mut last_state = automaton.create_state()?;
  for i in 0..prefix.length {
    let state = automaton.create_state()?;
    let b = prefix.bytes[prefix.offset + i];
    automaton.add_transition_label(last_state, state, b as i32)?;
    last_state = state;
  }

  automaton.set_accept(last_state, true);
  automaton.add_transition(last_state, last_state, 0, 255)?;
  automaton.finish_state()?;

  debug_assert!(automaton.is_deterministic());
  Ok(automaton)
}

impl crate::core::util::accountable::Accountable for PrefixQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
