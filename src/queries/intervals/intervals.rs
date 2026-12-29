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
use super::disjunction_intervals_source::DisjunctionIntervalsSource;
use super::*;
use crate::core::search::{prefix_query, term_range_query};
use crate::core::util::automation::reg_exp::RegExp;
use crate::core::util::io_utils::IOUtils;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// Factory methods for creating [interval sources](IntervalsSource).
///
/// These sources implement the minimum-interval algorithms described in
/// [Efficient Optimally Lazy Algorithms for Minimal-Interval Semantics](https://vigna.di.unimi.it/ftp/papers/EfficientLazy.pdf).
///
/// By default, sources sensitive to internal gaps, such as [`phrase`](Self::phrase)
/// and [`maxgaps`](Self::maxgaps), rewrite their sub-sources to pull disjunctions
/// of different lengths up to the top of the interval tree. For example,
/// `PHRASE(OR(PHRASE("a", "b", "c"), "b"), "c")` rewrites to
/// `OR(PHRASE("a", "b", "c", "c"), PHRASE("b", "c"))` so documents containing
/// `"b c"` match.
///
/// Rewriting can make queries less efficient because more terms must be loaded.
/// In the example above the iterator for `"c"` is loaded twice. To favor speed
/// over accuracy, pass `false` to [`or_with_rewrite`](Self::or_with_rewrite).
pub struct Intervals;

impl Intervals {
  /// The default expansion limit for [`multiterm`](Self::multiterm).
  pub const DEFAULT_MAX_EXPANSIONS: usize = 128;

  /// Returns an [`IntervalsSource`] for occurrences of `term` supplied as indexed bytes.
  pub fn term_bytes(term: BytesRef<Vec<u8>>) -> TermIntervalsSource {
    TermIntervalsSource::new(term)
  }

  /// Returns an [`IntervalsSource`] for occurrences of the text term `term`.
  pub fn term<T: Into<String>>(term: T) -> TermIntervalsSource {
    Self::term_bytes(term.into().into())
  }

  /// Returns an [`IntervalsSource`] for a term, filtering each position by the
  /// value of the term's payload. The field must index positions and payloads.
  /// The `filter` receives `None` at positions without a payload.
  pub fn term_with_payload<
    T: Into<String>,
    F: Fn(Option<&[u8]>) -> bool + Send + Sync + 'static,
  >(
    term: T,
    filter: F,
  ) -> PayloadFilteredTermIntervalsSource {
    Self::term_bytes_with_payload(term.into().into(), filter)
  }

  /// Returns an [`IntervalsSource`] for a term, filtering each position by the
  /// value of the term's payload. The field must index positions and payloads.
  /// The `filter` receives `None` at positions without a payload.
  pub fn term_bytes_with_payload<F: Fn(Option<&[u8]>) -> bool + Send + Sync + 'static>(
    term: BytesRef<Vec<u8>>,
    filter: F,
  ) -> PayloadFilteredTermIntervalsSource {
    PayloadFilteredTermIntervalsSource::new(term, Arc::new(filter))
  }

  /// Returns an [`IntervalsSource`] for a phrase consisting of a list of terms.
  pub fn phrase_terms<S: Into<String>, I: Into<Vec<S>>>(terms: I) -> Result<IntervalsSourceEnum> {
    let mut terms = terms.into();
    if terms.len() == 1 {
      return Ok(Self::term(terms.remove(0)).into());
    }
    Self::phrase(terms.into_iter().map(Self::term))
  }

  /// Returns an [`IntervalsSource`] for a phrase consisting of a list of
  /// [interval sources](IntervalsSource).
  pub fn phrase<S: IntervalsSource + Into<IntervalsSourceEnum>, I: IntoIterator<Item = S>>(
    sources: I,
  ) -> Result<IntervalsSourceEnum> {
    BlockIntervalsSource::build(sources.into_iter().collect())
  }

  /// Returns the disjunction of the given sub-sources. The input can be an
  /// array, a vector, or any iterator over sources.
  ///
  /// The disjunction is automatically rewritten when wrapped by a source
  /// sensitive to internal gaps.
  pub fn or<S: Into<IntervalsSourceEnum>, I: IntoIterator<Item = S>>(
    sources: I,
  ) -> IntervalsSourceEnum {
    Self::or_with_rewrite(true, sources)
  }

  /// Returns the disjunction of the sub-sources in `sources`.
  ///
  /// Set `rewrite` to `false` to disable rewriting for intervals sensitive
  /// to internal gaps. This can be more efficient, but minimization may
  /// cause valid hits to be missed.
  pub fn or_with_rewrite<S: Into<IntervalsSourceEnum>, I: IntoIterator<Item = S>>(
    rewrite: bool,
    sources: I,
  ) -> IntervalsSourceEnum {
    DisjunctionIntervalsSource::create(sources, rewrite)
  }

  /// Returns the disjunction of all terms beginning with `prefix`.
  ///
  /// [`IntervalsSource::intervals`] returns an `IllegalState` error if the
  /// pattern expands to more than [`Self::DEFAULT_MAX_EXPANSIONS`] terms.
  pub fn prefix(prefix: &str) -> Result<MultiTermIntervalsSource> {
    Self::prefix_with_max_expansions(prefix, Self::DEFAULT_MAX_EXPANSIONS)
  }

  /// **Expert** Returns the disjunction of all terms beginning with `prefix`.
  ///
  /// **Warning** Setting `max_expansions` above [`Self::DEFAULT_MAX_EXPANSIONS`]
  /// can be slow and memory-intensive.
  ///
  /// `max_expansions` limits the number of terms per segment. Exceeding
  /// the query clause limit at construction returns an `IllegalArgument`
  /// error. Exceeding the expansion limit when obtaining
  /// [`intervals`](IntervalsSource::intervals) returns an `IllegalState` error.
  pub fn prefix_with_max_expansions(
    prefix: &str,
    max_expansions: usize,
  ) -> Result<MultiTermIntervalsSource> {
    Self::prefix_bytes(&BytesRef::from_string(prefix), max_expansions)
  }

  /// **Expert** Returns the disjunction of all terms beginning with the byte prefix `prefix`.
  ///
  /// **Warning** Setting `max_expansions` above [`Self::DEFAULT_MAX_EXPANSIONS`]
  /// can be slow and memory-intensive.
  ///
  /// `max_expansions` limits the number of terms per segment. Exceeding
  /// the query clause limit at construction returns an `IllegalArgument`
  /// error. Exceeding the expansion limit when obtaining
  /// [`intervals`](IntervalsSource::intervals) returns an `IllegalState` error.
  pub fn prefix_bytes(
    prefix: &BytesRef<Vec<u8>>,
    max_expansions: usize,
  ) -> Result<MultiTermIntervalsSource> {
    let ca =
      CompiledAutomaton::with_binary(prefix_query::to_automaton(prefix)?, false, true, true)?;
    MultiTermIntervalsSource::new(
      ca,
      max_expansions,
      format!("{}*", Term::get_string(prefix)?),
    )
  }

  /// Returns the disjunction of all terms matching the wildcard glob `pattern`.
  ///
  /// [`IntervalsSource::intervals`] returns an `IllegalState` error if the
  /// pattern expands to more than [`Self::DEFAULT_MAX_EXPANSIONS`] terms.
  /// See [`WildcardQuery`](crate::core::search::wildcard_query::WildcardQuery) for the glob syntax.
  pub fn wildcard<T: Into<String>>(pattern: T) -> Result<MultiTermIntervalsSource> {
    Self::wildcard_with_max_expansions(pattern, Self::DEFAULT_MAX_EXPANSIONS)
  }

  /// **Expert** Returns the disjunction of all terms matching the wildcard glob `pattern`.
  ///
  /// **Warning** Setting `max_expansions` above [`Self::DEFAULT_MAX_EXPANSIONS`]
  /// can be slow and memory-intensive.
  ///
  /// `max_expansions` limits the number of terms per segment. Exceeding
  /// the query clause limit at construction returns an `IllegalArgument`
  /// error. Exceeding the expansion limit when obtaining
  /// [`intervals`](IntervalsSource::intervals) returns an `IllegalState` error.
  /// See [`WildcardQuery`](crate::core::search::wildcard_query::WildcardQuery) for the glob syntax.
  pub fn wildcard_with_max_expansions<T: Into<String>>(
    pattern: T,
    max_expansions: usize,
  ) -> Result<MultiTermIntervalsSource> {
    let pattern = pattern.into();
    let ca = CompiledAutomaton::new(
      to_automaton(
        &Term::from_text("", &pattern),
        Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32,
      )?,
      false,
      true,
    )?;
    MultiTermIntervalsSource::new(ca, max_expansions, pattern)
  }

  /// Returns the disjunction of all terms matching the regular expression `pattern`.
  ///
  /// [`IntervalsSource::intervals`] returns an `IllegalState` error if the
  /// pattern expands to more than [`Self::DEFAULT_MAX_EXPANSIONS`] terms.
  /// See [`RegexpQuery`](crate::core::search::regexp_query::RegexpQuery) for the regular expression syntax.
  pub fn regexp(pattern: &str) -> Result<MultiTermIntervalsSource> {
    Self::regexp_with_max_expansions(pattern, Self::DEFAULT_MAX_EXPANSIONS)
  }

  /// **Expert** Returns the disjunction of all terms matching the regular expression `pattern`.
  ///
  /// **Warning** Setting `max_expansions` above [`Self::DEFAULT_MAX_EXPANSIONS`]
  /// can be slow and memory-intensive.
  ///
  /// `max_expansions` limits the number of terms per segment. Exceeding
  /// the query clause limit at construction returns an `IllegalArgument`
  /// error. Exceeding the expansion limit when obtaining
  /// [`intervals`](IntervalsSource::intervals) returns an `IllegalState` error.
  /// See [`RegexpQuery`](crate::core::search::regexp_query::RegexpQuery) for the regular expression syntax.
  pub fn regexp_with_max_expansions(
    pattern: &str,
    max_expansions: usize,
  ) -> Result<MultiTermIntervalsSource> {
    let automaton = RegExp::from_string(pattern)?.to_automaton()?;
    let automaton =
      Operations::determinize(&automaton, Operations::DEFAULT_DETERMINIZE_WORK_LIMIT)?.into_owned();
    let ca = CompiledAutomaton::with_binary(automaton, false, true, false)?;
    MultiTermIntervalsSource::new(ca, max_expansions, pattern)
  }

  /// Returns the disjunction of all terms in the given range.
  ///
  /// `lower` and `upper` specify the endpoints. Use `None` to leave either end
  /// open. Set `include_lower` or `include_upper` to `true` to include the
  /// corresponding endpoint.
  ///
  /// [`IntervalsSource::intervals`] returns an `IllegalState` error if the
  /// pattern expands to more than [`Self::DEFAULT_MAX_EXPANSIONS`] terms.
  pub fn range(
    lower: Option<&str>,
    upper: Option<&str>,
    include_lower: bool,
    include_upper: bool,
  ) -> Result<MultiTermIntervalsSource> {
    Self::range_with_max_expansions(
      lower,
      upper,
      include_lower,
      include_upper,
      Self::DEFAULT_MAX_EXPANSIONS,
    )
  }

  /// **Expert** Returns the disjunction of all terms in the given range.
  ///
  /// `lower` and `upper` specify the endpoints. Use `None` to leave either end
  /// open. Set `include_lower` or `include_upper` to `true` to include the
  /// corresponding endpoint.
  ///
  /// **Warning** Setting `max_expansions` above [`Self::DEFAULT_MAX_EXPANSIONS`]
  /// can be slow and memory-intensive.
  ///
  /// `max_expansions` limits the number of terms per segment. Exceeding
  /// the query clause limit at construction returns an `IllegalArgument`
  /// error. Exceeding the expansion limit when obtaining
  /// [`intervals`](IntervalsSource::intervals) returns an `IllegalState` error.
  pub fn range_with_max_expansions(
    lower: Option<&str>,
    upper: Option<&str>,
    include_lower: bool,
    include_upper: bool,
    max_expansions: usize,
  ) -> Result<MultiTermIntervalsSource> {
    Self::range_bytes(
      lower.map(BytesRef::from_string).as_ref(),
      upper.map(BytesRef::from_string).as_ref(),
      include_lower,
      include_upper,
      max_expansions,
    )
  }

  /// **Expert** Returns the disjunction of all terms in the given range.
  ///
  /// `lower` and `upper` specify the byte endpoints. Use `None` to leave either end
  /// open. Set `include_lower` or `include_upper` to `true` to include the
  /// corresponding endpoint.
  ///
  /// **Warning** Setting `max_expansions` above [`Self::DEFAULT_MAX_EXPANSIONS`]
  /// can be slow and memory-intensive.
  ///
  /// `max_expansions` limits the number of terms per segment. Exceeding
  /// the query clause limit at construction returns an `IllegalArgument`
  /// error. Exceeding the expansion limit when obtaining
  /// [`intervals`](IntervalsSource::intervals) returns an `IllegalState` error.
  pub fn range_bytes(
    lower: Option<&BytesRef<Vec<u8>>>,
    upper: Option<&BytesRef<Vec<u8>>>,
    include_lower: bool,
    include_upper: bool,
    max_expansions: usize,
  ) -> Result<MultiTermIntervalsSource> {
    let automaton = term_range_query::to_automaton(lower, upper, include_lower, include_upper)?;
    let ca = CompiledAutomaton::with_binary(automaton, false, true, true)?;
    let pattern = format!(
      "{{{},{}}}",
      lower
        .map(Term::get_string)
        .transpose()?
        .as_deref()
        .unwrap_or("* "),
      upper
        .map(Term::get_string)
        .transpose()?
        .as_deref()
        .unwrap_or("*")
    );
    MultiTermIntervalsSource::new(ca, max_expansions, pattern)
  }

  /// Matches the disjunction of intervals for terms within `max_edits` of `term`.
  ///
  /// `max_edits` must be between zero and
  /// [`LevenshteinAutomata::MAXIMUM_SUPPORTED_DISTANCE`](crate::core::util::automation::levenshtein_automata::LevenshteinAutomata::MAXIMUM_SUPPORTED_DISTANCE),
  /// inclusive. Use [`FuzzyQuery::DEFAULT_MAX_EDITS`] for the default.
  ///
  /// See [`fuzzy_term_with_options`](Self::fuzzy_term_with_options).
  pub fn fuzzy_term<T: Into<String>>(term: T, max_edits: i32) -> Result<MultiTermIntervalsSource> {
    Self::fuzzy_term_with_options(
      term,
      max_edits,
      FuzzyQuery::DEFAULT_PREFIX_LENGTH,
      FuzzyQuery::DEFAULT_TRANSPOSITIONS,
      Self::DEFAULT_MAX_EXPANSIONS,
    )
  }

  /// Matches the disjunction of intervals for terms within `max_edits` of `term`.
  ///
  /// Delegates to [`multiterm_with_max_expansions`](Self::multiterm_with_max_expansions)
  /// with an automaton from [`FuzzyQuery`].
  ///
  /// `max_edits` must be between zero and
  /// [`LevenshteinAutomata::MAXIMUM_SUPPORTED_DISTANCE`](crate::core::util::automation::levenshtein_automata::LevenshteinAutomata::MAXIMUM_SUPPORTED_DISTANCE),
  /// inclusive. Use [`FuzzyQuery::DEFAULT_MAX_EDITS`] for the default.
  ///
  /// `prefix_length` is the length of the common, non-fuzzy prefix.
  /// `max_expansions` limits the number of terms to match in each segment.
  /// See [`Self::multiterm_with_max_expansions`] for the applicable limits.
  ///
  /// **Warning** Setting `max_expansions` above [`Self::DEFAULT_MAX_EXPANSIONS`]
  /// can be slow and memory-intensive.
  ///
  /// Set `transpositions` to `true` to count a transposition as a single edit.
  /// With `false`, comparisons use the classic Levenshtein algorithm.
  pub fn fuzzy_term_with_options<T: Into<String>>(
    term: T,
    max_edits: i32,
    prefix_length: usize,
    transpositions: bool,
    max_expansions: usize,
  ) -> Result<MultiTermIntervalsSource> {
    let term = term.into();
    let ca = FuzzyQuery::get_fuzzy_automaton(&term, max_edits, prefix_length, transpositions)?;
    Self::multiterm_with_max_expansions(ca, max_expansions, format!("{term}~{max_edits}"))
  }

  /// **Expert** Returns the disjunction of all terms accepted by the automaton `ca`.
  /// The string `pattern` represents the automaton and is used mainly in
  /// error messages.
  ///
  /// [`IntervalsSource::intervals`] returns an `IllegalState` error if the
  /// pattern expands to more than [`Self::DEFAULT_MAX_EXPANSIONS`] terms.
  pub fn multiterm<T: Into<String>>(
    ca: CompiledAutomaton,
    pattern: T,
  ) -> Result<MultiTermIntervalsSource> {
    Self::multiterm_with_max_expansions(ca, Self::DEFAULT_MAX_EXPANSIONS, pattern)
  }

  /// **Expert** Returns the disjunction of all terms accepted by the automaton `ca`.
  /// The string `pattern` represents the automaton and is used mainly in
  /// error messages.
  ///
  /// **Warning** Setting `max_expansions` above [`Self::DEFAULT_MAX_EXPANSIONS`]
  /// can be slow and memory-intensive.
  ///
  /// `max_expansions` limits the number of terms per segment. Exceeding
  /// the query clause limit at construction returns an `IllegalArgument`
  /// error. Exceeding the expansion limit when obtaining
  /// [`intervals`](IntervalsSource::intervals) returns an `IllegalState` error.
  pub fn multiterm_with_max_expansions<T: Into<String>>(
    ca: CompiledAutomaton,
    max_expansions: usize,
    pattern: T,
  ) -> Result<MultiTermIntervalsSource> {
    MultiTermIntervalsSource::new(ca, max_expansions, pattern)
  }

  /// Filters `source`, keeping intervals whose inclusive span from start to end
  /// is at most `width` positions.
  pub fn maxwidth<S: Into<IntervalsSourceEnum>>(width: i32, source: S) -> MaxWidth {
    FilteredIntervalsSource::max_width(source.into(), width)
  }

  /// Keeps intervals from `source` with at most `gaps` positions between
  /// their immediate sub-intervals. See [`IntervalIterator::gaps`].
  pub fn maxgaps<S: IntervalsSource>(gaps: i32, source: S) -> Result<IntervalsSourceEnum> {
    FilteredIntervalsSource::max_gaps(source, gaps)
  }

  /// Wraps `source` and extends each interval by `before` positions on the left
  /// and `after` positions on the right.
  ///
  /// Use this to add fixed gaps to a block query. The following phrase matches
  /// `a b`, followed by two arbitrary terms, followed by `c`.
  ///
  /// ```
  /// # use rlucene::queries::intervals::{Intervals, IntervalsSourceEnum};
  /// let phrase = Intervals::phrase([
  ///     IntervalsSourceEnum::from(Intervals::term("a")),
  ///     Intervals::extend(Intervals::term("b"), 0, 2).into(),
  ///     Intervals::term("c").into(),
  /// ])?;
  /// # Ok::<(), rlucene::core::util::error::lucene_error::LuceneError>(())
  /// ```
  ///
  /// [`IntervalIterator::gaps`] delegates directly to the wrapped iterator
  /// and excludes the extensions.
  pub fn extend<S: Into<IntervalsSourceEnum>>(
    source: S,
    before: i32,
    after: i32,
  ) -> ExtendedIntervalsSource {
    ExtendedIntervalsSource::new(source.into(), before, after)
  }

  /// Creates an ordered [`IntervalsSource`].
  ///
  /// Returns intervals in which all the sub-sources in `sources` appear in
  /// the given order. Empty `sources` produce an `IllegalArgument` error.
  pub fn ordered<S: Eq + Into<IntervalsSourceEnum>, I: IntoIterator<Item = S>>(
    sources: I,
  ) -> Result<IntervalsSourceEnum> {
    OrderedIntervalsSource::build(sources.into_iter().collect())
  }

  /// Creates an unordered [`IntervalsSource`]. When several eligible intervals
  /// end at the same position, only the narrowest one is returned. For example,
  /// searching for `Intervals::unordered([Intervals::term("apple"), Intervals::term("banana")])`
  /// in `"apple wolf apple orange banana"` returns only `"apple orange banana"`.
  ///
  /// All the sub-sources in `sources` must appear. They may overlap.
  pub fn unordered<S: Eq + Into<IntervalsSourceEnum>, I: IntoIterator<Item = S>>(
    sources: I,
  ) -> IntervalsSourceEnum {
    UnorderedIntervalsSource::build(sources.into_iter().collect())
  }

  /// Creates an unordered [`IntervalsSource`] in which both sub-sources
  /// must appear without overlapping.
  pub fn unordered_no_overlaps<A: Into<IntervalsSourceEnum>, B: Into<IntervalsSourceEnum>>(
    a: A,
    b: B,
  ) -> Result<IntervalsSourceEnum> {
    let (a, b) = (a.into(), b.into());
    Ok(Self::or([
      Self::ordered([a.clone(), b.clone()])?,
      Self::ordered([b, a])?,
    ]))
  }

  /// Returns intervals from `source` using the specified `field` for every lookup.
  ///
  /// This allows intervals to be compared across differently analyzed fields,
  /// for example to search for stemmed terms near unstemmed terms.
  pub fn fix_field<T: Into<String>, S: IntervalsSource + Clone + Into<IntervalsSourceEnum>>(
    field: T,
    source: S,
  ) -> FixedFieldIntervalsSource<S> {
    FixedFieldIntervalsSource::new(field.into(), source)
  }

  /// Filters `minuend` to intervals that do not overlap any interval from
  /// `subtrahend`.
  pub fn non_overlapping<S: Into<IntervalsSourceEnum>, R: Into<IntervalsSourceEnum>>(
    minuend: S,
    subtrahend: R,
  ) -> NonOverlappingIntervalsSource {
    NonOverlappingIntervalsSource::new(minuend.into(), subtrahend.into())
  }

  /// Filters `source` to intervals that overlap an interval from `reference`.
  pub fn overlapping<S: Into<IntervalsSourceEnum>, R: Into<IntervalsSourceEnum>>(
    source: S,
    reference: R,
  ) -> OverlappingIntervalsSource {
    OverlappingIntervalsSource::new(source.into(), reference.into())
  }

  /// Excludes intervals from `minuend` within the specified distance of
  /// `subtrahend`. Extending each `subtrahend` interval by `positions` on both
  /// sides defines the range that a retained interval must avoid.
  pub fn not_within<S: Into<IntervalsSourceEnum>, R: Into<IntervalsSourceEnum>>(
    minuend: S,
    positions: i32,
    subtrahend: R,
  ) -> NonOverlappingIntervalsSource {
    NonOverlappingIntervalsSource::new(
      minuend.into(),
      Self::extend(subtrahend, positions, positions).into(),
    )
  }

  /// Keeps intervals from `source` within the specified distance of `reference`.
  /// Each must fit inside a reference interval extended by at most `positions`
  /// on each side.
  pub fn within<S: Into<IntervalsSourceEnum>, R: Into<IntervalsSourceEnum>>(
    source: S,
    positions: i32,
    reference: R,
  ) -> Result<IntervalsSourceEnum> {
    Self::contained_by(source, Self::extend(reference, positions, positions))
  }

  /// Returns intervals from `minuend` that contain no intervals from `subtrahend`.
  pub fn not_containing<S: IntervalsSource, R: Into<IntervalsSourceEnum>>(
    minuend: S,
    subtrahend: R,
  ) -> Result<IntervalsSourceEnum> {
    NotContainingIntervalsSource::build(minuend, subtrahend.into())
  }

  /// Returns intervals from `big` that contain one or more intervals from `small`.
  pub fn containing<B: IntervalsSource, S: Into<IntervalsSourceEnum>>(
    big: B,
    small: S,
  ) -> Result<IntervalsSourceEnum> {
    ContainingIntervalsSource::build(big, small.into())
  }

  /// Returns intervals from `small` that do not appear within intervals from `big`.
  pub fn not_contained_by<S: Into<IntervalsSourceEnum>, B: IntervalsSource>(
    small: S,
    big: B,
  ) -> Result<IntervalsSourceEnum> {
    NotContainedByIntervalsSource::build(small.into(), big)
  }

  /// Returns intervals from `small` that appear within intervals from `big`.
  pub fn contained_by<S: Into<IntervalsSourceEnum>, B: IntervalsSource>(
    small: S,
    big: B,
  ) -> Result<IntervalsSourceEnum> {
    ContainedByIntervalsSource::build(small.into(), big)
  }

  /// Returns intervals spanning combinations of intervals from `min_should_match`
  /// of the given sources.
  pub fn at_least<
    S: Eq + std::fmt::Display + Into<IntervalsSourceEnum>,
    I: IntoIterator<Item = S>,
  >(
    min_should_match: usize,
    sources: I,
  ) -> IntervalsSourceEnum {
    let sources: Vec<S> = sources.into_iter().collect();
    if min_should_match == sources.len() {
      return Self::unordered(sources);
    }
    if min_should_match > sources.len() {
      return Self::no_intervals(format!(
        "Too few sources to match minimum of [{min_should_match}]: [{}]",
        sources
          .iter()
          .map(ToString::to_string)
          .collect::<Vec<_>>()
          .join(", ")
      ))
      .into();
    }
    IntervalsSourceEnum::AtLeast(MinimumShouldMatchIntervalsSource::new(
      min_should_match,
      sources.into_iter().map(Into::into).collect(),
    ))
  }

  /// Returns intervals from `source` that occur before intervals from `reference`.
  pub fn before<S: Into<IntervalsSourceEnum>, R: Into<IntervalsSourceEnum>>(
    source: S,
    reference: R,
  ) -> Result<IntervalsSourceEnum> {
    ContainedByIntervalsSource::build(
      source.into(),
      Self::extend(
        IntervalsSourceEnum::Offset(Box::new(reference.into()), true),
        i32::MAX,
        0,
      ),
    )
  }

  /// Returns intervals from `source` that occur after intervals from `reference`.
  pub fn after<S: Into<IntervalsSourceEnum>, R: Into<IntervalsSourceEnum>>(
    source: S,
    reference: R,
  ) -> Result<IntervalsSourceEnum> {
    ContainedByIntervalsSource::build(
      source.into(),
      Self::extend(
        IntervalsSourceEnum::Offset(Box::new(reference.into()), false),
        0,
        i32::MAX,
      ),
    )
  }

  /// Returns a source that produces no intervals.
  ///
  /// The source includes `reason` in its `to_string()` output.
  pub fn no_intervals<T: Into<String>>(reason: T) -> NoMatchIntervalsSource {
    NoMatchIntervalsSource::new(reason)
  }

  /// Returns intervals for the tokens in the [`TokenStream`] produced by
  /// the [`Analyzer`] `analyzer` when analyzing `text` as the contents of `field`.
  ///
  /// `max_gaps` limits the number of gaps between the sub-intervals produced
  /// from tokens. Use `-1` for unlimited gaps. Set `ordered` to `true` to enforce
  /// token order or `false` to allow any order.
  ///
  /// Returns an empty [`IntervalsSource`] if the analysis produces no tokens.
  /// Propagates I/O errors.
  pub fn analyzed_text(
    text: &str,
    analyzer: &dyn Analyzer,
    field: &str,
    max_gaps: i32,
    ordered: bool,
  ) -> Result<IntervalsSourceEnum> {
    let mut ts = analyzer.token_stream_from_text(field, text.into())?;

    let result = catch_unwind(AssertUnwindSafe(|| {
      Self::analyzed_token_stream(&mut *ts, max_gaps, ordered)
    }));
    let close = catch_unwind(AssertUnwindSafe(|| ts.close()));
    IOUtils::use_or_suppress_caught_result(result, close)
  }

  /// Returns intervals for the tokens in `stream`. This is the low-level
  /// counterpart of [`analyzed_text`](Self::analyzed_text). The [`TokenStream`]
  /// may be fully or partially consumed when this method returns. The caller
  /// retains responsibility for closing the stream.
  ///
  /// `max_gaps` limits the number of gaps between the sub-intervals produced
  /// from tokens. Use `-1` for unlimited gaps. Set `ordered` to `true` to enforce
  /// token order or `false` to allow any order.
  ///
  /// Returns an empty [`IntervalsSource`] if the analysis produces no tokens.
  /// Propagates I/O errors.
  pub fn analyzed_token_stream<S: TokenStream<Attrs = Attributes>>(
    stream: &mut S,
    max_gaps: i32,
    ordered: bool,
  ) -> Result<IntervalsSourceEnum> {
    if stream.is_caching_token_filter() {
      IntervalBuilder::analyze_text(stream, max_gaps, ordered)
    } else {
      IntervalBuilder::analyze_text(&mut CachingTokenFilter::new(stream), max_gaps, ordered)
    }
  }
}
