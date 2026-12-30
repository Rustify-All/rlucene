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
use crate::core::index::filtered_terms_enum::{
  AcceptStatus, FilteredTermsEnum, FilteredTermsEnumBase,
};
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::prefix_coded_terms::{
  PrefixCodedTermsArc, PrefixCodedTermsBuilder, TermIteratorArc,
};
use crate::core::index::term::Term;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query::{
  ConstantScoreBlendedRewrite, MultiTermQuery, MultiTermQuerySet, RewriteMethod, RewriteMethodEnum,
};
use crate::core::search::query::{Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::HasIdentity;
use crate::core::util::accountable::Accountable;
use crate::core::util::automation::automata::Automata;
use crate::core::util::automation::byte_run_automaton::ByteRunAutomaton;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::borrow::Cow;
use std::fmt::{Debug, Formatter, Write as _};
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

// Reuse the immutable packed representation for empty queries. Each
// iterator keeps its own position.
static EMPTY_TERM_DATA: LazyLock<PrefixCodedTermsArc> =
  LazyLock::new(|| PrefixCodedTermsBuilder::new().finish_arc());

/// Matches any of a set of terms. By default, the score is the query boost,
/// just as for a constant-score Boolean query containing only optional clauses.
/// The two queries below produce the same scores.
///
/// ```rust
/// use rlucene::core::index::term::Term;
/// use rlucene::core::search::{boolean_clause::Occur, boolean_query::Builder};
/// use rlucene::core::search::{constant_score_query::ConstantScoreQuery, term_in_set_query::TermInSetQuery, term_query::TermQuery};
///
/// let first = TermInSetQuery::new("field", ["foo", "bar"])?;
/// let mut clauses = Builder::new();
/// for word in ["foo", "bar"] {
///     clauses.add(TermQuery::new(Term::from_text("field", word)), Occur::Should)?;
/// }
/// let second = ConstantScoreQuery::new(clauses.build());
/// # let _ = (first, second);
/// # Ok::<(), rlucene::core::util::error::lucene_error::LuceneError>(())
/// ```
///
/// The default blended constant-score rewrite uses a regular disjunction
/// for a few terms. For many terms it collects the least costly matches in
/// a bit set and merges a bounded number of more expensive iterators as it
/// goes. Use [`Self::new_with_rewrite_method`] to select a doc values rewrite
/// or to score individual terms with a scoring Boolean rewrite.
#[derive(Clone)]
pub struct TermInSetQuery {
  id: Identity,
  field: String,
  term_data: PrefixCodedTermsArc,
  // Cache the hash of the packed term data for reuse in equality and hashing.
  term_data_hash_code: u64,
  rewrite_method: RewriteMethodEnum,
}

impl TermInSetQuery {
  pub(crate) fn get_rewrite_method(&self) -> &RewriteMethodEnum {
    &self.rewrite_method
  }

  /// Create a new TermInSetQuery that matches documents containing any of the specified terms.
  ///
  /// Accepts arrays, vectors, or iterators of text, byte buffers, or `BytesRef` values.
  /// For an empty query, pass `std::iter::empty::<BytesRef<Vec<u8>>>()`.
  pub fn new<T, I, B>(field: T, terms: I) -> Result<Self>
  where
    T: Into<String>,
    I: IntoIterator<Item = B>,
    B: Into<BytesRef<Vec<u8>>>,
  {
    let field = field.into();
    let term_data = Self::pack_terms(&field, terms.into_iter().map(Into::into).collect())?;
    Ok(Self::from_term_data(field, term_data))
  }

  /// Matches any supplied term using `rewrite_method`. Accepts arrays, vectors
  /// or iterators of text, byte buffers or `BytesRef` values. For an empty set,
  /// pass `std::iter::empty::<BytesRef<Vec<u8>>>()`.
  pub fn new_with_rewrite_method<R, T, I, B>(rewrite_method: R, field: T, terms: I) -> Result<Self>
  where
    R: Into<RewriteMethodEnum>,
    T: Into<String>,
    I: IntoIterator<Item = B>,
    B: Into<BytesRef<Vec<u8>>>,
  {
    let field = field.into();
    let term_data = Self::pack_terms(&field, terms.into_iter().map(Into::into).collect())?;
    Ok(Self::from_rewrite_method_and_term_data(
      rewrite_method,
      field,
      term_data,
    ))
  }

  fn from_term_data(field: String, term_data: PrefixCodedTermsArc) -> Self {
    Self::from_rewrite_method_and_term_data(ConstantScoreBlendedRewrite, field, term_data)
  }

  fn from_rewrite_method_and_term_data<R>(
    rewrite_method: R,
    field: String,
    term_data: PrefixCodedTermsArc,
  ) -> Self
  where
    R: Into<RewriteMethodEnum>,
  {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    term_data.hash(&mut hasher);
    let term_data_hash_code = hasher.finish();
    Self {
      id: Identity::default(),
      field,
      term_data,
      term_data_hash_code,
      rewrite_method: rewrite_method.into(),
    }
  }

  fn pack_terms(field: &str, mut terms: Vec<BytesRef<Vec<u8>>>) -> Result<PrefixCodedTermsArc> {
    if terms.is_empty() {
      return Ok(EMPTY_TERM_DATA.clone());
    }
    // Preserve the fast path for input already in byte order.
    if !terms.is_sorted() {
      terms.sort_unstable();
    }
    let mut builder = PrefixCodedTermsBuilder::new();
    let mut previous: Option<BytesRef<Vec<u8>>> = None;
    for term in terms {
      // Equal terms are adjacent after sorting, so keep only the first.
      if previous.as_ref().is_some_and(|previous| previous == &term) {
        continue;
      }
      builder.add(field, &term)?;
      previous = Some(term);
    }
    Ok(builder.finish_arc())
  }

  pub fn get_terms_count(&self) -> i64 {
    self.term_data.size()
  }

  pub(crate) fn clone_with_rewrite_method<R>(&self, rewrite_method: R) -> Self
  where
    R: Into<RewriteMethodEnum>,
  {
    Self {
      id: Identity::default(),
      field: self.field.clone(),
      term_data: self.term_data.clone(),
      term_data_hash_code: self.term_data_hash_code,
      rewrite_method: rewrite_method.into(),
    }
  }

  /// Returns an iterator over the encoded query terms for inspection.
  ///
  /// This API is experimental.
  pub fn get_bytes_ref_iterator(&self) -> Result<TermIteratorArc> {
    self.term_data.iterator()
  }

  fn equals_to(&self, other: &TermInSetQuery) -> bool {
    // Only compare the packed data after the hash check. A nonempty set
    // encodes its field. Empty sets share the same data regardless of field.
    // The rewrite method does not participate in this comparison.
    self.term_data_hash_code == other.term_data_hash_code && self.term_data == other.term_data
  }
}

impl HasIdentity for TermInSetQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl QueryBase for TermInSetQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn to_string(&self, _field: &str) -> Result<String> {
    let mut builder = String::new();
    builder.push_str(&self.field);
    builder.push_str(":(");

    let mut iterator = self.term_data.iterator()?;
    let mut first = true;
    while let Some(term) = iterator.next()? {
      if !first {
        builder.push(' ');
      }
      first = false;
      let term = term.as_ref();
      let text = term
        .offset
        .checked_add(term.length)
        .and_then(|end| term.bytes.get(term.offset..end))
        .and_then(|bytes| std::str::from_utf8(bytes).ok());
      match text {
        Some(text) => builder.push_str(text),
        None => write!(builder, "{term}")?,
      }
    }
    builder.push(')');
    Ok(builder)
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
    self.rewrite_method.rewrite(searcher, self).map(Some)
  }

  fn visit<QV>(&self, visitor: &mut QV) -> Result<()>
  where
    QV: QueryVisitor,
  {
    if !visitor.accept_field(&self.field) {
      return Ok(());
    }
    let query = self.into();
    if self.term_data.size() == 1
      && let Some(term) = self.term_data.iterator()?.next()?
    {
      visitor.consume_terms(query, &[Term::new(self.field.clone(), term.into_owned())])?;
    }
    if self.term_data.size() > 1 {
      visitor.consume_terms_matching(query, &self.field, || {
        Ok(Some(self.as_byte_run_automaton()?))
      })?;
    }
    Ok(())
  }
}

impl TermInSetQuery {
  /// Builds a byte automaton accepting the union of the stored terms so a
  /// query visitor can test membership without expanding them into clauses.
  fn as_byte_run_automaton(&self) -> Result<ByteRunAutomaton> {
    // TODO: Reuse a compiled automaton to avoid rebuilding the union just for the visitor.
    let mut iterator = self.term_data.iterator()?;
    ByteRunAutomaton::with_bool(
      Automata::make_binary_string_union_from_iter(&mut iterator)?,
      true,
    )
  }
}

impl Debug for TermInSetQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
    match self.to_string("") {
      Ok(s) => write!(f, "{}", s),
      Err(_) => Err(std::fmt::Error),
    }
  }
}

impl Eq for TermInSetQuery {}

impl PartialEq for TermInSetQuery {
  fn eq(&self, other: &Self) -> bool {
    self.equals_to(other)
  }
}

impl Hash for TermInSetQuery {
  fn hash<H>(&self, state: &mut H)
  where
    H: Hasher,
  {
    self.term_data_hash_code.hash(state);
  }
}

impl Accountable for TermInSetQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    self.term_data.ram_bytes_used()
  }
}

impl MultiTermQuery for TermInSetQuery {
  fn get_field(&self) -> &str {
    &self.field
  }

  type TermsEnum<T>
    = FilteredTermsEnum<T::TermsEnum, SetEnum>
  where
    T: Terms;

  fn get_terms_enum<T>(&self, terms: T) -> Result<Self::TermsEnum<T>>
  where
    T: Terms + Clone,
  {
    SetEnum::new(terms.iterator()?, &self.term_data)
  }

  fn get_terms_count(&self) -> i64 {
    self.get_terms_count()
  }

  fn to_query(&self) -> Query {
    MultiTermQuerySet::from(self.clone()).into()
  }
}

/// Intersects sorted query terms with the term dictionary. Advance the packed
/// terms sequentially, then seek the dictionary to the next candidate.
pub struct SetEnum {
  iterator: TermIteratorArc,
  has_seek_term: bool,
}

impl SetEnum {
  pub fn new<TE>(
    terms_enum: TE,
    term_data: &PrefixCodedTermsArc,
  ) -> Result<FilteredTermsEnum<TE, Self>>
  where
    TE: TermsEnum,
  {
    let mut iterator = term_data.iterator()?;
    let has_seek_term = iterator.set_next()?;
    Ok(FilteredTermsEnum::new(
      terms_enum,
      SetEnum {
        iterator,
        has_seek_term,
      },
    ))
  }
}

impl FilteredTermsEnumBase for SetEnum {
  fn accept(&mut self, term: &BytesRef<&[u8]>, _ord: i64) -> Result<AcceptStatus> {
    let mut cmp = std::cmp::Ordering::Equal;
    // Catch up to the dictionary term. Equality is a match.
    while self.has_seek_term && {
      cmp = self.iterator.builder.bytes().compare_to(term);
      cmp.is_lt()
    } {
      self.has_seek_term = self.iterator.set_next()?;
    }

    if !self.has_seek_term {
      Ok(AcceptStatus::End)
    } else if cmp.is_eq() {
      Ok(AcceptStatus::YesAndSeek)
    } else {
      Ok(AcceptStatus::NoAndSeek)
    }
  }

  fn next_seek_term(
    &mut self,
    current: Option<&BytesRef<&[u8]>>,
  ) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    // A new seek must advance strictly past the current dictionary term.
    if let Some(current) = current {
      while self.has_seek_term && !self.iterator.builder.bytes().compare_to(current).is_gt() {
        self.has_seek_term = self.iterator.set_next()?;
      }
    }
    Ok(
      self
        .has_seek_term
        .then(|| Cow::Borrowed(self.iterator.builder.bytes())),
    )
  }
}
