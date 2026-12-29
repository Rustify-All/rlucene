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
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;

use super::{ParseException, date_range};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerEnum};
use crate::core::document::date_tools::Resolution;
use crate::core::index::bytes_ref::BytesRef;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::term::Term;
use crate::core::search::boolean_clause::{BooleanClause, Occur};
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::match_all_docs_query::MatchAllDocsQuery;
use crate::core::search::multi_phrase_query::Builder as MultiPhraseQueryBuilder;
use crate::core::search::multi_term_query::{ConstantScoreBlendedRewrite, RewriteMethodEnum};
use crate::core::search::phrase_query::{Builder as PhraseQueryBuilder, PhraseQuery};
use crate::core::search::prefix_query::PrefixQuery;
use crate::core::search::query::Query;
use crate::core::search::regexp_query::RegexpQuery;
use crate::core::search::term_range_query::TermRangeQuery;
use crate::core::search::wildcard_query::WildcardQuery;
use crate::core::util::automation::automaton_provider::DefaultProvider;
use crate::core::util::automation::operations::Operations;
use crate::core::util::automation::reg_exp::RegExp;
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use crate::core::util::query_builder::QueryBuilder;
use crate::queryparser::flexible::standard::common_query_parser_configuration::{
  CommonQueryParserConfiguration, Locale, TimeZone,
};

/// Implicit operator between query terms. Change it with
/// [`QueryParserBase::set_default_operator`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
  Or,
  And,
}

/// Conjunction introducing a clause.
#[allow(
  non_camel_case_types,
  reason = "Matches the classic Lucene parser constants."
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conjunction {
  CONJ_NONE,
  CONJ_AND,
  CONJ_OR,
}

/// Modifier introducing a clause.
#[allow(
  non_camel_case_types,
  reason = "Matches the classic Lucene parser constants."
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
  MOD_NONE,
  MOD_NOT,
  MOD_REQ,
}

/// Bare term forms recognized by the classic grammar.
///
/// The grammar selects wildcard, prefix, and regexp forms before considering a fuzzy suffix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BareTokenKind<'a> {
  Term,
  Prefix,
  Wildcard,
  Regexp,
  /// Carries the image of the fuzzy suffix token, including its leading tilde.
  Fuzzy(&'a str),
}

/// Configuration and query builder shared by classic query parsers.
///
/// Parsers embed this state and implement [`ClassicQueryParser`] for the
/// grammar entry points. This keeps query construction separate from
/// the syntax rules in `QueryParser.jj`.
pub struct QueryParserBase {
  query_builder: QueryBuilder<AnalyzerEnum>,
  /// Operator used to combine query terms.
  operator: Operator,
  multi_term_rewrite_method: RewriteMethodEnum,
  allow_leading_wildcard: bool,
  field: Option<String>,
  phrase_slop: i32,
  fuzzy_min_sim: f32,
  fuzzy_prefix_length: i32,
  locale: Locale,
  time_zone: TimeZone,
  // Default date resolution.
  date_resolution: Option<Resolution>,
  // Field names mapped to their date resolutions.
  field_to_date_resolution: HashMap<String, Resolution>,
  auto_generate_phrase_queries: bool,
  determinize_work_limit: i32,
}

impl QueryParserBase {
  // Allow calls to set_default_operator without naming the Operator enum.
  /// Alternative form of [`Operator::And`].
  pub const AND_OPERATOR: Operator = Operator::And;

  /// Alternative form of [`Operator::Or`].
  pub const OR_OPERATOR: Operator = Operator::Or;

  /// Creates the base for the given default field and analyzer.
  pub fn new<F, A>(field: F, analyzer: A) -> Self
  where
    F: Into<String>,
    A: Into<AnalyzerEnum>,
  {
    Self::with_default_field(Some(field.into()), analyzer)
  }

  // A multi-field parser can leave the default field unspecified.
  pub(super) fn with_default_field<A: Into<AnalyzerEnum>>(
    field: Option<String>,
    analyzer: A,
  ) -> Self {
    Self {
      query_builder: QueryBuilder::new(analyzer.into()),
      operator: Self::OR_OPERATOR,
      multi_term_rewrite_method: ConstantScoreBlendedRewrite.into(),
      allow_leading_wildcard: false,
      field,
      phrase_slop: 0,
      fuzzy_min_sim: FuzzyQuery::DEFAULT_MAX_EDITS as f32,
      fuzzy_prefix_length: FuzzyQuery::DEFAULT_PREFIX_LENGTH as i32,
      locale: date_range::default_locale(),
      time_zone: date_range::default_time_zone(),
      date_resolution: None,
      field_to_date_resolution: HashMap::new(),
      auto_generate_phrase_queries: false,
      determinize_work_limit: Operations::DEFAULT_DETERMINIZE_WORK_LIMIT as i32,
    }
  }

  /// Initializes the parser with the default field for query terms and
  /// the analyzer used to find them in the input. This also disables
  /// automatic phrase generation.
  pub fn init<F, A>(&mut self, field: F, analyzer: A)
  where
    F: Into<String>,
    A: Into<AnalyzerEnum>,
  {
    self.query_builder.set_analyzer(analyzer.into());
    self.field = Some(field.into());
    self.set_auto_generate_phrase_queries(false);
  }

  /// Returns the default field when the parser has one.
  pub fn get_field(&self) -> Option<&str> {
    self.field.as_deref()
  }

  /// Returns whether phrase queries are generated automatically.
  /// See [`Self::set_auto_generate_phrase_queries`].
  pub fn get_auto_generate_phrase_queries(&self) -> bool {
    self.auto_generate_phrase_queries
  }

  /// Automatically generates phrase queries when analysis of whitespace-delimited
  /// text yields multiple terms. This behavior may be unsuitable for some languages.
  ///
  /// When false, phrase queries require double quotes.
  pub fn set_auto_generate_phrase_queries(&mut self, value: bool) {
    self.auto_generate_phrase_queries = value;
  }

  /// Sets the implicit Boolean operator. With the default [`Self::OR_OPERATOR`],
  /// unmodified terms are optional. For example, `capital of Hungary` is
  /// equivalent to `capital OR of OR Hungary`. With [`Self::AND_OPERATOR`],
  /// the same query requires every term, as in `capital AND of AND Hungary`.
  pub fn set_default_operator(&mut self, operator: Operator) {
    self.operator = operator;
  }

  /// Returns the implicit Boolean operator, either [`Self::AND_OPERATOR`]
  /// or [`Self::OR_OPERATOR`].
  pub fn get_default_operator(&self) -> Operator {
    self.operator
  }

  /// Sets the `resolution` for range queries on `field`. Passing `None`
  /// restores the default date resolution for the field.
  pub fn set_field_date_resolution<F, R>(&mut self, field: F, resolution: R)
  where
    F: Into<String>,
    R: Into<Option<Resolution>>,
  {
    let field = field.into();
    if let Some(resolution) = resolution.into() {
      // The map allocates storage lazily on the first insertion.
      self.field_to_date_resolution.insert(field, resolution);
    } else {
      self.field_to_date_resolution.remove(&field);
    }
  }

  /// Returns the date resolution for range queries on `field`, or `None`
  /// if neither a field-specific nor a default resolution has been set.
  pub fn get_date_resolution(&self, field: &str) -> Option<Resolution> {
    // Fall back to the default when the map is empty or the field is absent.
    self
      .field_to_date_resolution
      .get(field)
      .copied()
      .or(self.date_resolution)
  }

  /// Sets the maximum effort used to determinize a query automaton.
  /// Regular expressions exceeding this limit produce a
  /// [`LuceneErrorKind::TooComplexToDeterminize`] error.
  pub fn set_determinize_work_limit(&mut self, determinize_work_limit: i32) {
    self.determinize_work_limit = determinize_work_limit;
  }

  /// Returns the maximum effort used to determinize a query automaton.
  /// Regular expressions exceeding this limit produce a
  /// [`LuceneErrorKind::TooComplexToDeterminize`] error.
  pub fn get_determinize_work_limit(&self) -> i32 {
    self.determinize_work_limit
  }

  /// Returns the query builder used by this parser.
  pub fn query_builder(&self) -> &QueryBuilder<AnalyzerEnum> {
    &self.query_builder
  }

  /// Returns the query builder for updating analyzer and query construction options.
  pub fn query_builder_mut(&mut self) -> &mut QueryBuilder<AnalyzerEnum> {
    &mut self.query_builder
  }

  /// Removes escape characters, keeping a single backslash for a double escape.
  ///
  /// Supports Unicode escapes such as `\u0041`, which produces `A`. Malformed escape
  /// sequences report a zero-based UTF-16 source position. An unpaired surrogate in
  /// the decoded output reports position `-1`.
  pub fn discard_escape_char(input: &str) -> std::result::Result<String, ParseException> {
    Self::unescape(input).map(Cow::into_owned)
  }

  pub(super) fn unescape(input: &str) -> std::result::Result<Cow<'_, str>, ParseException> {
    let Some(first_escape) = input.find('\\') else {
      return Ok(Cow::Borrowed(input));
    };

    // Removing escapes can shorten the text. Reserve room for the input
    // and let the string track the actual length of the decoded output.
    let mut output = String::with_capacity(input.len());
    output.push_str(&input[..first_escape]);
    let mut remaining = &input[first_escape..];
    let mut unpaired_surrogate = false;

    // Each iteration begins with the escape character of the next sequence.
    while let Some(escape) = remaining.strip_prefix('\\') {
      let mut chars = escape.chars();
      match chars.next() {
        Some('u') => {
          // Decode an escaped Unicode character.
          let (decoded, rest) = Self::decode_unicode_escape(input, chars.as_str())?;
          remaining = rest;
          if let Some(ch) = decoded {
            output.push(ch);
          } else {
            unpaired_surrogate = true;
          }
        },
        Some(ch) => {
          // A backslash escapes this character literally.
          output.push(ch);
          remaining = chars.as_str();
        },
        None => {
          return Err(ParseException::new(
            "Term can not end with escape character.",
            Self::utf16_position(input, input.len() - remaining.len()),
          ));
        },
      }

      let next_escape = remaining.find('\\').unwrap_or(remaining.len());
      output.push_str(&remaining[..next_escape]);
      remaining = &remaining[next_escape..];
    }

    // Malformed escape sequences take precedence over unpaired surrogates.
    if unpaired_surrogate {
      return Err(ParseException::new(
        "Unpaired surrogate in Unicode escape sequence.",
        -1,
      ));
    }
    Ok(Cow::Owned(output))
  }

  /// Decodes a Unicode escape and, if needed, the immediately following escape.
  fn decode_unicode_escape<'a>(
    input: &str,
    digits: &'a str,
  ) -> std::result::Result<(Option<char>, &'a str), ParseException> {
    let (unit, remaining) = Self::read_unicode_escape(input, digits)?;
    if (0xD800..0xDC00).contains(&unit)
      && let Some(digits) = remaining.strip_prefix("\\u")
    {
      let (next_unit, remaining) = Self::read_unicode_escape(input, digits)?;
      let decoded = char::decode_utf16([unit, next_unit])
        .next()
        .and_then(std::result::Result::ok);
      return Ok((decoded, remaining));
    }

    Ok((char::from_u32(u32::from(unit)), remaining))
  }

  /// Reads the four hexadecimal digits following the escape introducer.
  fn read_unicode_escape<'a>(
    input: &str,
    digits: &'a str,
  ) -> std::result::Result<(u16, &'a str), ParseException> {
    let digit_start = input.len() - digits.len();
    let mut chars = digits.char_indices();
    // Accumulate the UTF-16 code unit. Each shift multiplies the previous
    // digits by 16, giving weights of 16^3, 16^2, 16 and 1 in order.
    let mut code_unit = 0;
    for _ in 0..4 {
      let (offset, digit) = chars.next().ok_or_else(|| {
        ParseException::new(
          "Truncated Unicode escape sequence.",
          Self::utf16_position(input, digit_start - 2),
        )
      })?;
      code_unit = (code_unit << 4) | Self::hex_to_int(digit, input, digit_start + offset)?;
    }
    Ok((code_unit, chars.as_str()))
  }

  /// Returns the numeric value of the hexadecimal digit.
  fn hex_to_int(
    digit: char,
    input: &str,
    position: usize,
  ) -> std::result::Result<u16, ParseException> {
    digit.to_digit(16).map(|value| value as u16).ok_or_else(|| {
      // A supplementary character's first UTF-16 unit is a surrogate.
      let digit = if digit.len_utf16() == 2 {
        char::REPLACEMENT_CHARACTER
      } else {
        digit
      };
      ParseException::new(
        format!("Non-hex character in Unicode escape sequence: {digit}"),
        Self::utf16_position(input, position),
      )
    })
  }

  fn utf16_position(input: &str, byte_position: usize) -> i32 {
    i32::try_from(input[..byte_position].encode_utf16().count()).unwrap_or(i32::MAX)
  }

  /// Escapes classic query parser syntax characters with a preceding backslash.
  pub fn escape(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for ch in input.chars() {
      // These characters are part of the query syntax and must be escaped.
      if matches!(
        ch,
        '\\'
          | '+'
          | '-'
          | '!'
          | '('
          | ')'
          | ':'
          | '^'
          | '['
          | ']'
          | '"'
          | '{'
          | '}'
          | '~'
          | '*'
          | '?'
          | '|'
          | '&'
          | '/'
      ) {
        output.push('\\');
      }
      output.push(ch);
    }
    output
  }
}

impl CommonQueryParserConfiguration for QueryParserBase {
  /// Returns the minimum similarity for fuzzy queries.
  fn get_fuzzy_min_sim(&self) -> f32 {
    self.fuzzy_min_sim
  }

  /// Sets the minimum similarity for fuzzy queries. The default is `2.0`.
  fn set_fuzzy_min_sim(&mut self, fuzzy_min_sim: f32) {
    self.fuzzy_min_sim = fuzzy_min_sim;
  }

  /// Returns the prefix length for fuzzy queries.
  fn get_fuzzy_prefix_length(&self) -> i32 {
    self.fuzzy_prefix_length
  }

  /// Sets the prefix length for fuzzy queries. The default is zero.
  fn set_fuzzy_prefix_length(&mut self, fuzzy_prefix_length: i32) {
    self.fuzzy_prefix_length = fuzzy_prefix_length;
  }

  /// Sets the default phrase slop. Zero, the default, requires exact matches.
  fn set_phrase_slop(&mut self, phrase_slop: i32) {
    self.phrase_slop = phrase_slop;
  }

  /// Returns the default slop for phrases.
  fn get_phrase_slop(&self) -> i32 {
    self.phrase_slop
  }

  /// Allows leading `*` or `?` in prefix and wildcard queries. Disabled by
  /// default because leading wildcards can be very slow on large indexes.
  fn set_allow_leading_wildcard(&mut self, allow_leading_wildcard: bool) {
    self.allow_leading_wildcard = allow_leading_wildcard;
  }

  /// See [`Self::set_allow_leading_wildcard`].
  fn get_allow_leading_wildcard(&self) -> bool {
    self.allow_leading_wildcard
  }

  fn set_multi_term_rewrite_method<R>(&mut self, method: R)
  where
    R: Into<RewriteMethodEnum>,
  {
    self.multi_term_rewrite_method = method.into();
  }

  /// See [`Self::set_multi_term_rewrite_method`].
  fn get_multi_term_rewrite_method(&self) -> Option<&RewriteMethodEnum> {
    Some(&self.multi_term_rewrite_method)
  }

  /// Sets the locale for date ranges and other locale-sensitive operations.
  /// The analyzer handles case normalization for query terms.
  fn set_locale(&mut self, locale: Locale) {
    self.locale = locale;
  }

  /// Gives specialized parsers access to the current locale.
  fn get_locale(&self) -> Option<&Locale> {
    Some(&self.locale)
  }

  fn set_time_zone(&mut self, time_zone: TimeZone) {
    self.time_zone = time_zone;
  }

  fn get_time_zone(&self) -> Option<&TimeZone> {
    Some(&self.time_zone)
  }

  /// Sets the default date resolution for range queries on fields without
  /// their own setting. Use [`Self::set_field_date_resolution`] for a specific field.
  fn set_date_resolution<R>(&mut self, date_resolution: R)
  where
    R: Into<Option<Resolution>>,
  {
    self.date_resolution = date_resolution.into();
  }

  fn set_enable_position_increments(&mut self, enabled: bool) {
    self.query_builder.set_enable_position_increments(enabled);
  }

  fn get_enable_position_increments(&self) -> bool {
    self.query_builder.get_enable_position_increments()
  }

  fn get_analyzer(&self) -> Option<&AnalyzerEnum> {
    Some(self.query_builder.get_analyzer())
  }
}

/// Grammar entry points and query construction hooks of the classic query parser.
///
/// Implementors supply the grammar and store the shared [`QueryParserBase`].
/// They can specialize any of the default query construction methods.
pub trait ClassicQueryParser {
  /// Parser state borrowing one query string.
  type Input<'a>;

  /// Returns the shared configuration and query builder.
  fn base(&self) -> &QueryParserBase;

  // These two methods connect the parser state to the grammar.
  /// Resets the grammar to read the supplied query.
  fn re_init<'a>(&self, query: &'a str) -> Self::Input<'a>;

  /// Parses a query followed by the end of the input.
  ///
  /// The field is absent when a multi-field parser must expand an unqualified clause.
  fn top_level_query(
    &self,
    field: Option<&str>,
    input: &mut Self::Input<'_>,
  ) -> Result<Option<Query>>;

  /// Parses the string `query` into a [`Query`]. An empty analyzed query
  /// becomes an empty Boolean query. Syntax failures return a
  /// [`ParseException`] wrapped in the result's error.
  fn parse(&self, query: &str) -> Result<Query> {
    let mut input = self.re_init(query);
    let field = self.base().get_field();
    // A top-level query must consume the entire input through EOF.
    match self.top_level_query(field, &mut input) {
      Ok(Some(query)) => Ok(query),
      Ok(None) => Ok(self.new_boolean_query().build().into()),
      Err(error) => {
        // Include the original query in the reported parsing error.
        let (message, position) = match error.kind() {
          LuceneErrorKind::Parse { source, .. } => (source.message.as_str(), source.position),
          LuceneErrorKind::TooManyClauses(_) => ("too many boolean clauses", 0),
          _ => return Err(error),
        };
        Err(
          ParseException {
            message: format!("Cannot parse '{query}': {message}"),
            position,
            error: Some(error),
          }
          .into(),
        )
      },
    }
  }

  /// Adds a clause, adjusting the preceding clause for explicit conjunctions.
  ///
  /// Returns an illegal state error if the clause is both required and prohibited.
  fn add_clause(
    &self,
    clauses: &mut Vec<BooleanClause>,
    conjunction: Conjunction,
    modifier: Modifier,
    query: Option<Query>,
  ) -> Result<()> {
    use Conjunction::{CONJ_AND, CONJ_OR};
    use Modifier::{MOD_NOT, MOD_REQ};

    let operator = self.base().get_default_operator();

    // If this term is introduced by AND, make the preceding term required
    // unless it is already prohibited.
    if conjunction == CONJ_AND
      && let Some(previous) = clauses.last_mut()
      && !previous.is_prohibited()
    {
      previous.occur = Occur::Must;
    }

    // With AND as the default, an explicit OR makes the preceding term optional
    // unless it is prohibited. This keeps -a OR b and turns +a OR b into a OR b.
    // Otherwise a OR b would retain the initially required a, yielding +a OR b.
    if operator == Operator::And
      && conjunction == CONJ_OR
      && let Some(previous) = clauses.last_mut()
      && !previous.is_prohibited()
    {
      previous.occur = Occur::Should;
    }

    // The analyzer may have filtered out this term. The previous clause still
    // needs to reflect the conjunction introducing the term.
    let Some(query) = query else {
      return Ok(());
    };

    let prohibited = modifier == MOD_NOT;
    let required = if operator == Operator::Or {
      // AND or + makes the term required. NOT or - prohibits it.
      // A clause cannot be both required and prohibited.
      modifier == MOD_REQ || (conjunction == CONJ_AND && !prohibited)
    } else {
      // In AND mode, require the term unless it is prohibited or introduced by OR.
      !prohibited && conjunction != CONJ_OR
    };
    let occur = match (required, prohibited) {
      (true, false) => Occur::Must,
      (false, false) => Occur::Should,
      (false, true) => Occur::MustNot,
      (true, true) => {
        return Err(LuceneError::illegal_state(
          "Clause cannot be both required and prohibited",
        ));
      },
    };
    clauses.push(self.new_boolean_clause(query, occur));
    Ok(())
  }

  /// Adds clauses generated from analysis over text containing whitespace
  /// and no explicit operators. The default operator determines whether
  /// clauses are [`Occur::Must`] (AND) or [`Occur::Should`] (OR).
  ///
  /// Flatten a Boolean query containing only term queries by adding its
  /// clauses individually with their original occurrences. For other
  /// Boolean queries, each immediate child keeps its nested clauses and
  /// uses the occurrence of the default operator. Add any other query as
  /// a single clause with that occurrence.
  fn add_multi_term_clauses(&self, clauses: &mut Vec<BooleanClause>, query: Option<Query>) {
    // The analyzer may have filtered out all terms.
    let Some(query) = query else {
      return;
    };
    match query {
      Query::Boolean(query)
        if query
          .clauses()
          .iter()
          .all(|clause| matches!(clause.query, Query::Term(_))) =>
      {
        clauses.extend(query.clauses);
      },
      query => {
        let occur = self.base().get_default_operator().occur();
        if let Query::Boolean(query) = query {
          for clause in query.clauses {
            clauses.push(self.new_boolean_clause(clause.take_query(), occur));
          }
        } else {
          clauses.push(self.new_boolean_clause(query, occur));
        }
      },
    }
  }

  /// Builds a field query with the configured analyzer.
  /// Implementations may reject field queries with a [`ParseException`].
  fn get_field_query(
    &self,
    field: Option<&str>,
    query_text: &str,
    quoted: bool,
  ) -> Result<Option<Query>> {
    self.new_field_query(
      self.base().query_builder.get_analyzer(),
      require_field(field)?,
      query_text,
      quoted,
    )
  }

  /// Builds a field query with the supplied analyzer.
  /// Implementations may reject field queries with a [`ParseException`].
  fn new_field_query<A: Analyzer + ?Sized>(
    &self,
    analyzer: &A,
    field: &str,
    query_text: &str,
    quoted: bool,
  ) -> Result<Option<Query>> {
    let base = self.base();
    base.query_builder.create_field_query(
      analyzer,
      base.get_default_operator().occur(),
      field,
      query_text,
      quoted || base.get_auto_generate_phrase_queries(),
      base.phrase_slop,
    )
  }

  /// Builds a quoted field query and applies slop to a phrase or multi-phrase result.
  /// The default delegates to [`Self::get_field_query`]. A custom parser can
  /// produce a `SpanNearQuery` in place of a phrase query or reject the
  /// syntax with a [`ParseException`].
  fn get_field_query_with_slop(
    &self,
    field: Option<&str>,
    query_text: &str,
    slop: i32,
  ) -> Result<Option<Query>> {
    let query = self.get_field_query(field, query_text, true)?;
    match query {
      Some(Query::Phrase(query)) => Ok(Some(add_slop_to_phrase(&query, slop)?.into())),
      Some(Query::MultiPhrase(query)) if query.get_slop() != slop => {
        let mut builder = MultiPhraseQueryBuilder::from_query(&query);
        builder.set_slop(slop)?;
        Ok(Some(builder.build().into()))
      },
      query => Ok(query),
    }
  }

  /// Builds a range query, converting short dates using the field's date resolution.
  fn get_range_query(
    &self,
    field: Option<&str>,
    part1: Option<&str>,
    part2: Option<&str>,
    start_inclusive: bool,
    end_inclusive: bool,
  ) -> Result<Option<Query>> {
    let field = require_field(field)?;
    let base = self.base();
    let (part1, part2) = date_range::convert_bounds(
      part1,
      part2,
      base.get_date_resolution(field),
      &base.locale,
      &base.time_zone,
      end_inclusive,
    );
    self
      .new_range_query(
        field,
        part1.as_deref(),
        part2.as_deref(),
        start_inclusive,
        end_inclusive,
      )
      .map(Some)
  }

  /// Builds a [`BooleanClause`] for the subquery `query`. The `occur`
  /// argument controls how this clause participates in document matching.
  fn new_boolean_clause(&self, query: Query, occur: Occur) -> BooleanClause {
    BooleanClause::new(query, occur)
  }

  /// Builds a [`PrefixQuery`] for the term `prefix` with the configured rewrite method.
  fn new_prefix_query(&self, prefix: Term) -> Result<Query> {
    PrefixQuery::with_rewrite(prefix, self.base().multi_term_rewrite_method.clone())
      .map(|query| Query::MultiTermQuery(query.into()))
  }

  /// Builds a [`RegexpQuery`] for the term `regexp` with the configured
  /// determinization limit and rewrite method.
  fn new_regexp_query(&self, regexp: Term) -> Result<Query> {
    let base = self.base();
    RegexpQuery::with_all(
      regexp,
      RegExp::ALL,
      0,
      &DefaultProvider,
      base.determinize_work_limit,
      base.multi_term_rewrite_method.clone(),
    )
    .map(|query| Query::MultiTermQuery(query.into()))
  }

  /// Builds a [`FuzzyQuery`] for `term` with the given `prefix_length`.
  /// The normalized term's Unicode code point count determines how
  /// `minimum_similarity` translates to a maximum number of edits.
  fn new_fuzzy_query(
    &self,
    term: Term,
    minimum_similarity: f32,
    prefix_length: i32,
  ) -> Result<Query> {
    // FuzzyQuery uses its own rewrite method. This factory cannot apply
    // the parser's constant-score rewrite to a fuzzy query.
    let num_edits = FuzzyQuery::float_to_edits(minimum_similarity, term.text()?.chars().count());
    let prefix_length = usize::try_from(prefix_length)
      .map_err(|_| LuceneError::illegal_argument("prefixLength cannot be negative"))?;
    FuzzyQuery::with_max_edits_and_prefix(term, num_edits, prefix_length)
      .map(|query| Query::MultiTermQuery(query.into()))
  }

  /// Builds a [`TermRangeQuery`] on `field`, normalizing the lower bound
  /// `part1` and upper bound `part2` when present. Set `start_inclusive`
  /// or `end_inclusive` to include the corresponding endpoint.
  fn new_range_query(
    &self,
    field: &str,
    part1: Option<&str>,
    part2: Option<&str>,
    start_inclusive: bool,
    end_inclusive: bool,
  ) -> Result<Query> {
    let base = self.base();
    let analyzer = base.query_builder.get_analyzer();
    let start = part1
      .map(|bound| analyzer.normalize(field, bound))
      .transpose()?;
    let end = part2
      .map(|bound| analyzer.normalize(field, bound))
      .transpose()?;
    TermRangeQuery::with_rewrite(
      field,
      start,
      end,
      start_inclusive,
      end_inclusive,
      base.multi_term_rewrite_method.clone(),
    )
    .map(|query| Query::MultiTermQuery(query.into()))
  }

  /// Builds a [`MatchAllDocsQuery`] matching every document.
  fn new_match_all_docs_query(&self) -> Query {
    MatchAllDocsQuery::new().into()
  }

  /// Builds a [`WildcardQuery`] for the wildcard `term` with the configured
  /// determinization limit and rewrite method.
  fn new_wildcard_query(&self, term: Term) -> Result<Query> {
    let base = self.base();
    WildcardQuery::with_rewrite(
      term,
      base.determinize_work_limit,
      base.multi_term_rewrite_method.clone(),
    )
    .map(|query| Query::MultiTermQuery(query.into()))
  }

  /// Builds a Boolean query from the supplied clauses. An empty list indicates
  /// that the analyzer removed all of the terms.
  ///
  /// Implementations may customize how the [`BooleanClause`] values are
  /// joined or return a [`ParseException`] to reject the query.
  fn get_boolean_query(&self, clauses: Vec<BooleanClause>) -> Result<Option<Query>> {
    if clauses.is_empty() {
      // All clause words were filtered out by the analyzer.
      return Ok(None);
    }
    let mut builder = self.new_boolean_query();
    for clause in clauses {
      builder.add_clause(clause)?;
    }
    Ok(Some(builder.build().into()))
  }

  /// Builds a Boolean query builder for clauses produced by the grammar.
  fn new_boolean_query(&self) -> BooleanQueryBuilder {
    BooleanQueryBuilder::new()
  }

  /// Builds a query on `field` for a `term` containing one or more `?` or
  /// `*` wildcards. A lone trailing `*` on a prefix is handled separately
  /// by [`Self::get_prefix_query`].
  ///
  /// Ordinary tokenization can damage wildcard patterns. The parser
  /// normalizes literal portions, which may lowercase them, and preserves
  /// wildcard and escape syntax. Implementations may customize analysis or
  /// return a [`ParseException`] to reject wildcard queries.
  fn get_wildcard_query(&self, field: Option<&str>, term: &str) -> Result<Option<Query>> {
    let field = require_field(field)?;
    if field == "*" && term == "*" {
      return Ok(Some(self.new_match_all_docs_query()));
    }
    if !self.base().allow_leading_wildcard && term.starts_with(['*', '?']) {
      return Err(
        ParseException::new(
          "'*' or '?' not allowed as first character in WildcardQuery",
          0,
        )
        .into(),
      );
    }
    let analyzer = self.base().query_builder.get_analyzer();
    self
      .new_wildcard_query(Term::new(field, analyze_wildcard(analyzer, field, term)?))
      .map(Some)
  }

  /// Builds a query on `field` for the regular expression in `term`.
  /// Ordinary tokenization can damage patterns. Normalization may lowercase
  /// the expression. Implementations may customize this handling or return
  /// a [`ParseException`] to reject regular expressions.
  fn get_regexp_query(&self, field: Option<&str>, term: &str) -> Result<Option<Query>> {
    let field = require_field(field)?;
    // Normalize the whole expression. Analyzers producing binary terms
    // may be unable to normalize a text pattern.
    let bytes = self
      .base()
      .query_builder
      .get_analyzer()
      .normalize(field, term)?;
    self.new_regexp_query(Term::new(field, bytes)).map(Some)
  }

  /// Builds a query on `field` when the only wildcard is a final `*`.
  /// Pass `term` **without** that star. This special case of
  /// [`Self::get_wildcard_query`] can use a more efficient prefix query.
  ///
  /// The prefix bypasses ordinary tokenization, which can disrupt wildcard
  /// patterns. Normalization may lowercase the prefix. Implementations may
  /// customize this handling or return a [`ParseException`] to reject prefix
  /// queries.
  fn get_prefix_query(&self, field: Option<&str>, term: &str) -> Result<Option<Query>> {
    let field = require_field(field)?;
    if !self.base().allow_leading_wildcard && term.starts_with('*') {
      return Err(
        ParseException::new("'*' not allowed as first character in PrefixQuery", 0).into(),
      );
    }
    let bytes = self
      .base()
      .query_builder
      .get_analyzer()
      .normalize(field, term)?;
    self.new_prefix_query(Term::new(field, bytes)).map(Some)
  }

  /// Builds a query on `field` for a `term` with a fuzzy suffix (`~`),
  /// using the normalized term and `min_similarity`. As with
  /// [`Self::get_wildcard_query`], an implementation can reject this syntax
  /// with a [`ParseException`].
  fn get_fuzzy_query(
    &self,
    field: Option<&str>,
    term: &str,
    min_similarity: f32,
  ) -> Result<Option<Query>> {
    let field = require_field(field)?;
    let bytes = self
      .base()
      .query_builder
      .get_analyzer()
      .normalize(field, term)?;
    self
      .new_fuzzy_query(
        Term::new(field, bytes),
        min_similarity,
        self.base().fuzzy_prefix_length,
      )
      .map(Some)
  }

  /// Builds a query from a bare token and its operator.
  // Extracted from the JavaCC grammar.
  fn handle_bare_token_query(
    &self,
    field: Option<&str>,
    term: &str,
    kind: BareTokenKind<'_>,
  ) -> Result<Option<Query>> {
    let term_image = QueryParserBase::unescape(term)?;
    match kind {
      BareTokenKind::Wildcard => self.get_wildcard_query(field, term),
      BareTokenKind::Prefix => {
        let prefix = term
          .strip_suffix('*')
          .ok_or_else(|| ParseException::new("Prefix term must end with '*'.", 0))?;
        self.get_prefix_query(field, &QueryParserBase::unescape(prefix)?)
      },
      BareTokenKind::Regexp => {
        let regexp = term
          .strip_prefix('/')
          .and_then(|term| term.strip_suffix('/'))
          .ok_or_else(|| ParseException::new("Regexp term must be enclosed in '/'.", 0))?;
        self.get_regexp_query(field, regexp)
      },
      BareTokenKind::Fuzzy(fuzzy_slop) => self.handle_bare_fuzzy(field, fuzzy_slop, &term_image),
      BareTokenKind::Term => self.get_field_query(field, &term_image, false),
    }
  }

  /// Returns the distance specified by the fuzzy token, or the configured default.
  ///
  /// By default, parse the numeric part of `fuzzy_token` as an `f32`.
  /// If it is absent or invalid, use the configured minimum similarity.
  /// A custom parser may choose a distance based on the decoded term when the
  /// token specifies none.
  fn get_fuzzy_distance(&self, fuzzy_token: &str, _term: &str) -> f32 {
    parse_fuzzy_slop(fuzzy_token).unwrap_or(self.base().fuzzy_min_sim)
  }

  /// Validates a fuzzy distance and builds the query for a bare term.
  fn handle_bare_fuzzy(
    &self,
    field: Option<&str>,
    fuzzy_token: &str,
    term_image: &str,
  ) -> Result<Option<Query>> {
    let min_similarity = self.get_fuzzy_distance(fuzzy_token, term_image);
    if min_similarity < 0.0 {
      return Err(
        ParseException::new(
          "Minimum similarity for a FuzzyQuery has to be between 0.0f and 1.0f !",
          0,
        )
        .into(),
      );
    } else if min_similarity >= 1.0 && min_similarity != min_similarity as i32 as f32 {
      return Err(ParseException::new("Fractional edit distances are not allowed!", 0).into());
    }
    self.get_fuzzy_query(field, term_image, min_similarity)
  }

  /// Builds a quoted field query, applying a slop token when present.
  // Extracted from the JavaCC grammar.
  fn handle_quoted_term(
    &self,
    field: Option<&str>,
    term: &str,
    fuzzy_slop: Option<&str>,
  ) -> Result<Option<Query>> {
    // Fall back to the configured phrase slop.
    let slop = fuzzy_slop
      .and_then(parse_fuzzy_slop)
      .map_or(self.base().phrase_slop, |slop| slop as i32);
    let quoted = term
      .strip_prefix('"')
      .and_then(|term| term.strip_suffix('"'))
      .ok_or_else(|| ParseException::new("Quoted term must be enclosed in double quotes.", 0))?;
    self.get_field_query_with_slop(field, &QueryParserBase::unescape(quoted)?, slop)
  }

  /// Applies a boost to a query that survived analysis.
  // Extracted from the JavaCC grammar.
  fn handle_boost(&self, query: Option<Query>, boost: Option<&str>) -> Result<Option<Query>> {
    // Avoid boosting an absent query, for instance after removing stop words.
    match (query, boost) {
      (Some(query), Some(boost)) => {
        // Should an invalid boost be reported? The default factor has no effect.
        let factor = boost.parse().unwrap_or(1.0);
        Ok(Some(BoostQuery::new(query, factor)?.into()))
      },
      (query, _) => Ok(query),
    }
  }
}

fn require_field(field: Option<&str>) -> Result<&str> {
  field.ok_or_else(|| LuceneError::illegal_argument("a field is required to build this query"))
}

impl Operator {
  fn occur(self) -> Occur {
    match self {
      Self::Or => Occur::Should,
      Self::And => Occur::Must,
    }
  }
}

/// Rebuilds a phrase query with a slop value.
pub(super) fn add_slop_to_phrase(query: &PhraseQuery, slop: i32) -> Result<PhraseQuery> {
  let slop =
    usize::try_from(slop).map_err(|_| LuceneError::illegal_argument("Slop must be >= 0"))?;
  let mut builder = PhraseQueryBuilder::new();
  builder.set_slop(slop);
  for (term, &position) in query.get_terms().iter().zip(query.get_positions()) {
    builder.add(term.clone(), position)?;
  }
  builder.build()
}

/// Normalizes literal chunks while preserving wildcard and escape syntax.
fn analyze_wildcard(analyzer: &AnalyzerEnum, field: &str, term: &str) -> Result<BytesRef<Vec<u8>>> {
  // Exclude line terminators, including NEL and Unicode separators, from escapes.
  static WILDCARD_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    expect_invariant!(
      Regex::new(r"(\\[^\r\n\u{0085}\u{2028}\u{2029}])|([?*]+)"),
      "wildcard pattern is a fixed valid regular expression",
    )
  });

  let mut result = BytesRefBuilder::new();
  let mut last = 0;
  // Keep wildcards and escaped characters out of normalization where possible.
  for matched in WILDCARD_PATTERN.find_iter(term) {
    if matched.start() > 0 {
      result.append(&analyzer.normalize(field, &term[last..matched.start()])?)?;
    }
    // Append the matched syntax unchanged.
    let syntax = matched.as_str().as_bytes();
    result.append_with_range(syntax, 0, syntax.len())?;
    last = matched.end();
  }
  if last < term.len() {
    result.append(&analyzer.normalize(field, &term[last..])?)?;
  }
  Ok(result.get_bytes_owner())
}

fn parse_fuzzy_slop(image: &str) -> Option<f32> {
  let number = image.strip_prefix('~')?;
  match number {
    "NaN" | "+NaN" | "-NaN" => Some(f32::NAN),
    "Infinity" | "+Infinity" => Some(f32::INFINITY),
    "-Infinity" => Some(f32::NEG_INFINITY),
    number => {
      let number = number.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(number);
      if !number
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'.' | b'+' | b'-' | b'e' | b'E'))
      {
        return None;
      }
      number.parse().ok()
    },
  }
}
