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
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::Occur;
use crate::core::search::query::QueryRef;
use crate::core::util::automation::byte_run_automaton::ByteRunAutomaton;
use crate::core::util::error::lucene_error::Result;
use std::borrow::Borrow;
use std::collections::HashSet;

/// Allows recursion through a query tree.
///
/// See [`Query::visit`](crate::core::search::query::QueryBase::visit).
pub trait QueryVisitor {
  /// The visitor type used to visit a child query.
  type SubVisitor<'a>: QueryVisitor
  where
    Self: 'a;

  /// Receives a leaf query and the specific terms it matches. The default
  /// ignores both, so visitors can implement only the callbacks they need.
  fn consume_terms<T: Borrow<Term>>(&mut self, _query: QueryRef<'_>, _terms: &[T]) -> Result<()> {
    Ok(())
  }

  /// Receives a leaf query, a field and a supplier for the automaton that
  /// describes the matching terms. The default forwards `query` to
  /// [`Self::visit_leaf`] without invoking the supplier.
  ///
  /// This API is experimental.
  fn consume_terms_matching<A>(
    &mut self,
    query: QueryRef<'_>,
    _field: &str,
    _automaton: A,
  ) -> Result<()>
  where
    A: Fn() -> Result<Option<ByteRunAutomaton>>,
  {
    self.visit_leaf(query) // Preserve leaf notifications without building the automaton.
  }

  /// Visits a leaf query without enumerating its terms. This includes
  /// leaves that match without terms and the default handling of automaton
  /// queries. The default does nothing.
  fn visit_leaf(&mut self, _query: QueryRef<'_>) -> Result<()> {
    Ok(())
  }

  /// Whether or not this field is of interest to the visitor.
  ///
  /// Implement this to avoid collecting terms from heavy queries such as
  /// [`TermInSetQuery`](crate::core::search::term_in_set_query::TermInSetQuery) that are not
  /// running on fields of interest.
  fn accept_field(&self, _field: &str) -> bool {
    true
  }

  /// Checks a query field that can be absent, such as the field of an empty SpanOrQuery.
  ///
  /// The default accepts `None` and uses [`Self::accept_field`] for named fields.
  fn accept_optional_field(&self, field: Option<&str>) -> bool {
    field.is_none_or(|field| self.accept_field(field))
  }

  /// Pulls a visitor instance for visiting child clauses of a query.
  ///
  /// The [`default helper`](Self::default_get_sub_visitor) borrows this visitor for
  /// positive clauses and returns [`DefaultQueryVisitor::Empty`] for [`Occur::MustNot`].
  ///
  /// # Parameters
  ///
  /// - `occur`: the relationship between the parent and its children
  /// - `parent`: the query visited
  fn get_sub_visitor<'a>(&'a mut self, occur: Occur, parent: QueryRef<'_>) -> Self::SubVisitor<'a>;

  /// Helper for [`QueryVisitor::get_sub_visitor`] that skips prohibited clauses.
  fn default_get_sub_visitor<'a>(
    &'a mut self,
    occur: Occur,
    _parent: QueryRef<'_>,
  ) -> DefaultQueryVisitor<'a, Self> {
    if occur == Occur::MustNot {
      DefaultQueryVisitor::Empty
    } else {
      DefaultQueryVisitor::Visitor(self)
    }
  }
}

/// Visitor returned by [`QueryVisitor::default_get_sub_visitor`].
pub enum DefaultQueryVisitor<'a, V>
where
  V: ?Sized,
{
  Visitor(&'a mut V),
  Empty,
}

impl<V> QueryVisitor for DefaultQueryVisitor<'_, V>
where
  V: QueryVisitor + ?Sized,
{
  type SubVisitor<'a>
    = DefaultQueryVisitor<'a, V>
  where
    Self: 'a;

  fn consume_terms<T: Borrow<Term>>(&mut self, query: QueryRef<'_>, terms: &[T]) -> Result<()> {
    match self {
      Self::Visitor(visitor) => visitor.consume_terms(query, terms),
      Self::Empty => Ok(()),
    }
  }

  fn consume_terms_matching<S>(
    &mut self,
    query: QueryRef<'_>,
    field: &str,
    automaton: S,
  ) -> Result<()>
  where
    S: Fn() -> Result<Option<ByteRunAutomaton>>,
  {
    match self {
      Self::Visitor(visitor) => visitor.consume_terms_matching(query, field, automaton),
      Self::Empty => Ok(()),
    }
  }

  fn visit_leaf(&mut self, query: QueryRef<'_>) -> Result<()> {
    match self {
      Self::Visitor(visitor) => visitor.visit_leaf(query),
      Self::Empty => Ok(()),
    }
  }

  fn accept_field(&self, field: &str) -> bool {
    match self {
      Self::Visitor(visitor) => visitor.accept_field(field),
      Self::Empty => true,
    }
  }

  fn accept_optional_field(&self, field: Option<&str>) -> bool {
    match self {
      Self::Visitor(visitor) => visitor.accept_optional_field(field),
      Self::Empty => true,
    }
  }

  fn get_sub_visitor<'a>(
    &'a mut self,
    occur: Occur,
    _parent: QueryRef<'_>,
  ) -> Self::SubVisitor<'a> {
    match self {
      Self::Visitor(visitor) if occur != Occur::MustNot => {
        DefaultQueryVisitor::Visitor(&mut **visitor)
      },
      Self::Visitor(_) | Self::Empty => DefaultQueryVisitor::Empty,
    }
  }
}

impl<V> QueryVisitor for &mut V
where
  V: QueryVisitor + ?Sized,
{
  type SubVisitor<'a>
    = V::SubVisitor<'a>
  where
    Self: 'a;

  fn consume_terms<T: Borrow<Term>>(&mut self, query: QueryRef<'_>, terms: &[T]) -> Result<()> {
    (**self).consume_terms(query, terms)
  }

  fn consume_terms_matching<A>(
    &mut self,
    query: QueryRef<'_>,
    field: &str,
    automaton: A,
  ) -> Result<()>
  where
    A: Fn() -> Result<Option<ByteRunAutomaton>>,
  {
    (**self).consume_terms_matching(query, field, automaton)
  }

  fn visit_leaf(&mut self, query: QueryRef<'_>) -> Result<()> {
    (**self).visit_leaf(query)
  }

  fn accept_field(&self, field: &str) -> bool {
    (**self).accept_field(field)
  }

  fn accept_optional_field(&self, field: Option<&str>) -> bool {
    (**self).accept_optional_field(field)
  }

  fn get_sub_visitor<'a>(&'a mut self, occur: Occur, parent: QueryRef<'_>) -> Self::SubVisitor<'a> {
    (**self).get_sub_visitor(occur, parent)
  }
}

/// Collects explicitly reported terms from non-prohibited clauses into `term_set`.
/// Duplicates are inserted only once. This visitor does not expand automata or
/// consult the index to discover additional matching terms.
pub fn term_collector(term_set: &mut HashSet<Term>) -> impl QueryVisitor + use<'_> {
  TermCollector::Collector(term_set)
}

enum TermCollector<'a> {
  Collector(&'a mut HashSet<Term>),
  Empty(EmptyQueryVisitor),
}

impl QueryVisitor for TermCollector<'_> {
  type SubVisitor<'a>
    = TermCollector<'a>
  where
    Self: 'a;

  fn consume_terms<T: Borrow<Term>>(&mut self, _query: QueryRef<'_>, terms: &[T]) -> Result<()> {
    match self {
      Self::Collector(term_set) => {
        for term in terms {
          let term = Borrow::<Term>::borrow(term);
          if !term_set.contains(term) {
            term_set.insert(term.clone());
          }
        }
      },
      Self::Empty(_) => {},
    }
    Ok(())
  }

  fn get_sub_visitor<'a>(
    &'a mut self,
    occur: Occur,
    _parent: QueryRef<'_>,
  ) -> Self::SubVisitor<'a> {
    match self {
      Self::Collector(term_set) if occur != Occur::MustNot => TermCollector::Collector(term_set),
      Self::Collector(_) | Self::Empty(_) => TermCollector::Empty(EMPTY_VISITOR),
    }
  }
}

/// Unit visitor used by [`EMPTY_VISITOR`].
#[derive(Clone, Copy, Debug, Default)]
pub struct EmptyQueryVisitor;

impl QueryVisitor for EmptyQueryVisitor {
  type SubVisitor<'a>
    = EmptyQueryVisitor
  where
    Self: 'a;

  fn get_sub_visitor<'a>(
    &'a mut self,
    _occur: Occur,
    _parent: QueryRef<'_>,
  ) -> Self::SubVisitor<'a> {
    EMPTY_VISITOR
  }
}

/// A [`QueryVisitor`] implementation that does nothing.
pub const EMPTY_VISITOR: EmptyQueryVisitor = EmptyQueryVisitor;
