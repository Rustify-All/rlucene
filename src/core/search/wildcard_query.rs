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
use crate::core::util::automation::automata::Automata;
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::borrow::Cow;
use std::fmt::{Debug, Formatter};
use std::hash::Hash;
/// Matches a term pattern using [`AutomatonQuery`]. An unescaped `*` matches
/// zero or more characters, `?` matches one character, and `\` quotes the next
/// character. A leading `*` can force a scan of many dictionary terms. The
/// default rewrite is [`ConstantScoreBlendedRewrite`].
#[derive(Clone)]
pub struct WildcardQuery {
  base: AutomatonQuery,
}

impl WildcardQuery {
  pub(crate) fn get_rewrite_method(&self) -> &RewriteMethodEnum {
    self.base.get_rewrite_method()
  }

  /// Matches any sequence of characters, including the empty sequence.
  pub const WILDCARD_STRING: char = '*';

  /// Matches one Unicode scalar value.
  pub const WILDCARD_CHAR: char = '?';

  /// Quotes the next character. A final backslash matches itself.
  pub const WILDCARD_ESCAPE: char = '\\';

  /// Compiles `term` with the default determinization work limit and rewrite.
  pub fn new<TermInput>(term: TermInput) -> Result<Self>
  where
    TermInput: Into<Term>,
  {
    let term = term.into();
    Self::with_determinize_work_limit(term, Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32)
  }

  /// Compiles `term` with the given work limit and [`ConstantScoreBlendedRewrite`].
  pub fn with_determinize_work_limit<TermInput>(
    term: TermInput,
    determinize_work_limit: i32,
  ) -> Result<Self>
  where
    TermInput: Into<Term>,
  {
    let term = term.into();
    Self::with_rewrite(term, determinize_work_limit, ConstantScoreBlendedRewrite)
  }

  /// Compiles the pattern under the given work limit and wraps the character
  /// automaton with the supplied rewrite method.
  pub fn with_rewrite<R, TermInput>(
    term: TermInput,
    determinize_work_limit: i32,
    rewrite_method: R,
  ) -> Result<Self>
  where
    R: Into<RewriteMethodEnum>,
    TermInput: Into<Term>,
  {
    let term = term.into();
    let automaton = to_automaton(&term, determinize_work_limit)?;
    let base = AutomatonQuery::new(term, automaton, false, rewrite_method)?;
    Ok(Self { base })
  }
}

impl QueryBase for WildcardQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  /// Formats the wildcard pattern relative to the supplied field.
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

impl Debug for WildcardQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self.to_string("") {
      Ok(s) => write!(f, "{}", s),
      Err(_) => Err(std::fmt::Error),
    }
  }
}

impl HasIdentity for WildcardQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl MultiTermQuery for WildcardQuery {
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

impl Hash for WildcardQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: std::hash::Hasher,
  {
    self.base.hash(state);
  }
}

impl Eq for WildcardQuery {}

impl PartialEq for WildcardQuery {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base
  }
}

/// Builds and determinizes a concatenation of character automata under the
/// supplied work limit. The pattern is read from [`Term::text`], which falls
/// back to the printable byte representation for invalid UTF-8. This API is
/// for internal use.
pub fn to_automaton(wildcard_query: &Term, determinize_work_limit: i32) -> Result<Automaton> {
  let wildcard_text = wildcard_query.text()?;
  let mut chars = wildcard_text.chars();
  let mut automata = Vec::with_capacity(chars.clone().count());

  while let Some(c) = chars.next() {
    match c {
      WildcardQuery::WILDCARD_STRING => {
        automata.push(Automata::make_any_string()?);
      },
      WildcardQuery::WILDCARD_CHAR => {
        automata.push(Automata::make_any_char()?);
      },
      WildcardQuery::WILDCARD_ESCAPE => {
        // Escape the next code point, treating a trailing backslash as a literal backslash.
        let next = chars.next().unwrap_or(c) as i32;
        automata.push(Automata::make_char(next)?);
      },
      _ => {
        let cp = c as i32;
        automata.push(Automata::make_char(cp)?);
      },
    }
  }
  let a = Operations::concatenate_with_list(&automata)?;
  let v = Operations::determinize(&a, determinize_work_limit as usize)?;
  match v {
    Cow::Borrowed(_) => Ok(a),
    Cow::Owned(v) => Ok(v),
  }
}

impl crate::core::util::accountable::Accountable for WildcardQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
