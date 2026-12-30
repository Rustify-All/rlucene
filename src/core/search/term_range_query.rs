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
use crate::core::index::bytes_ref::BytesRefValue;
use crate::core::search::similarities_impl::similarities::Similarity;
use std::borrow::Cow;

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
use crate::core::util::HasIdentity;
use crate::core::util::automation::automata::Automata;
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{Debug, Formatter};
use std::hash::Hash;
/// Matches documents containing a term within a range in [`BytesRef`] byte order.
/// The default [`ConstantScoreBlendedRewrite`] visits matching terms and combines
/// their postings. A wide range can be much slower than an equivalent
/// [`PointRangeQuery`](crate::core::search::point_range_query::PointRangeQuery).
#[derive(Clone)]
pub struct TermRangeQuery {
  // The base term owns the lower bytes. Distinguish an absent lower bound
  // from a lower bound equal to the empty byte sequence.
  has_lower_term: bool,
  upper_term: Option<BytesRef<Vec<u8>>>,
  include_lower: bool,
  include_upper: bool,
  base: AutomatonQuery,
}
impl TermRangeQuery {
  pub(crate) fn get_rewrite_method(&self) -> &RewriteMethodEnum {
    self.base.get_rewrite_method()
  }

  /// Selects terms of `field` between the supplied byte endpoints using
  /// [`ConstantScoreBlendedRewrite`]. Include a supplied endpoint when its
  /// corresponding flag is true. `None` leaves that side unbounded regardless
  /// of the flag.
  pub fn new<T>(
    field: T,
    lower_term: Option<BytesRef<Vec<u8>>>,
    upper_term: Option<BytesRef<Vec<u8>>>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self>
  where
    T: Into<String>,
  {
    Self::with_rewrite(
      field,
      lower_term,
      upper_term,
      include_lower,
      include_upper,
      ConstantScoreBlendedRewrite,
    )
  }
  /// Builds a byte range on `field` using `rewrite_method`. For a present lower
  /// or upper endpoint, `include_lower` or `include_upper` controls whether equality
  /// matches. Either or both endpoints can be `None`. The binary interval treats
  /// an absent endpoint as unbounded, while the query retains the original flags
  /// for display and inspection.
  pub fn with_rewrite<T, R>(
    field: T,
    lower_term: Option<BytesRef<Vec<u8>>>,
    upper_term: Option<BytesRef<Vec<u8>>>,
    include_lower: bool,
    include_upper: bool,
    rewrite_method: R,
  ) -> Result<Self>
  where
    T: Into<String>,
    R: Into<RewriteMethodEnum>,
  {
    let automaton = to_automaton(
      lower_term.as_ref(),
      upper_term.as_ref(),
      include_lower,
      include_upper,
    )?;
    let has_lower_term = lower_term.is_some();
    let lower = lower_term.unwrap_or_default();
    let base = AutomatonQuery::new(Term::new(field, lower), automaton, true, rewrite_method)?;

    Ok(Self {
      has_lower_term,
      upper_term,
      include_lower,
      include_upper,
      base,
    })
  }
  /// Encodes the supplied text endpoints as UTF-8 bytes and uses
  /// [`ConstantScoreBlendedRewrite`].
  pub fn new_string_range<F, T, T2>(
    field: F,
    lower_term: Option<T>,
    upper_term: Option<T2>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<Self>
  where
    F: Into<String>,
    T: Into<String>,
    T2: Into<String>,
  {
    Self::new_string_range_with_rewrite(
      field,
      lower_term,
      upper_term,
      include_lower,
      include_upper,
      ConstantScoreBlendedRewrite,
    )
  }

  /// Encodes the supplied text endpoints as UTF-8 bytes and applies the chosen
  /// rewrite method. Missing endpoints stay unbounded.
  pub fn new_string_range_with_rewrite<F, R, T, T2>(
    field: F,
    lower_term: Option<T>,
    upper_term: Option<T2>,
    include_lower: bool,
    include_upper: bool,
    rewrite_method: R,
  ) -> Result<Self>
  where
    F: Into<String>,
    R: Into<RewriteMethodEnum>,
    T: Into<String>,
    T2: Into<String>,
  {
    let lower = lower_term.map(|s| BytesRef::from(s.into()));
    let upper = upper_term.map(|s| BytesRef::from(s.into()));

    Self::with_rewrite(
      field,
      lower,
      upper,
      include_lower,
      include_upper,
      rewrite_method,
    )
  }
  /// Returns the lower value of this range query.
  pub fn lower_term(&self) -> Option<&BytesRef<Vec<u8>>> {
    self.has_lower_term.then_some(self.base.term.bytes())
  }

  /// Returns the upper value of this range query.
  pub fn upper_term(&self) -> Option<&BytesRef<Vec<u8>>> {
    self.upper_term.as_ref()
  }

  /// Returns the supplied lower inclusion flag, even for an absent lower bound.
  pub fn includes_lower(&self) -> bool {
    self.include_lower
  }

  /// Returns the supplied upper inclusion flag, even for an absent upper bound.
  pub fn includes_upper(&self) -> bool {
    self.include_upper
  }
}

impl QueryBase for TermRangeQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  /// Formats the range relative to `field`. A bare `*` denotes an open end and
  /// an endpoint equal to `*` is escaped. Invalid UTF-8 returns an error.
  fn to_string(&self, field: &str) -> Result<String> {
    // TODO: Format raw term bytes too, as range endpoints need not be valid UTF-8.
    let lower_str = match self.lower_term() {
      Some(term) => {
        let s = BytesRefValue::utf8_to_string(term)?;
        if s == "*" {
          Cow::Borrowed("\\*")
        } else {
          Cow::Borrowed(s)
        }
      },
      None => Cow::Borrowed("*"),
    };
    let upper_str = match self.upper_term.as_ref() {
      Some(term) => {
        let s = BytesRefValue::utf8_to_string(term)?;
        if s == "*" {
          Cow::Borrowed("\\*")
        } else {
          Cow::Borrowed(s)
        }
      },
      None => Cow::Borrowed("*"),
    };
    let open = if self.include_lower { '[' } else { '{' };
    let close = if self.include_upper { ']' } else { '}' };
    if self.base.get_field() == field {
      Ok(format!("{open}{lower_str} TO {upper_str}{close}"))
    } else {
      Ok(format!(
        "{}:{open}{lower_str} TO {upper_str}{close}",
        self.base.get_field()
      ))
    }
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

impl Debug for TermRangeQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self.to_string("") {
      Ok(s) => write!(f, "{}", s),
      Err(_) => Err(std::fmt::Error),
    }
  }
}

impl HasIdentity for TermRangeQuery {
  fn identity(&self) -> &Identity {
    self.base.identity()
  }
}

impl MultiTermQuery for TermRangeQuery {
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
impl Hash for TermRangeQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: std::hash::Hasher,
  {
    self.base.hash(state);
    if self.include_lower {
      1231.hash(state);
    } else {
      1237.hash(state);
    }

    if self.include_upper {
      1231.hash(state);
    } else {
      1237.hash(state);
    }

    self.lower_term().hash(state);
    self.upper_term.hash(state);
  }
}
impl Eq for TermRangeQuery {}
impl PartialEq for TermRangeQuery {
  fn eq(&self, other: &Self) -> bool {
    self.base == other.base
      && self.include_lower == other.include_lower
      && self.include_upper == other.include_upper
      && self.lower_term() == other.lower_term()
      && self.upper_term == other.upper_term
  }
}
pub fn to_automaton(
  lower_term: Option<&BytesRef<Vec<u8>>>,
  upper_term: Option<&BytesRef<Vec<u8>>>,
  mut include_lower: bool,
  mut include_upper: bool,
) -> Result<Automaton> {
  // The binary interval builder requires inclusive flags on unbounded endpoints.
  if lower_term.is_none() {
    include_lower = true;
  }

  if upper_term.is_none() {
    include_upper = true;
  }

  Automata::make_binary_interval(lower_term, include_lower, upper_term, include_upper)
}

impl crate::core::util::accountable::Accountable for TermRangeQuery {
  fn ram_bytes_used(&self) -> crate::core::util::error::lucene_error::Result<i64> {
    Ok(crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED)
  }
}
