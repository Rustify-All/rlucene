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
use std::collections::VecDeque;

use smallvec::SmallVec;

use super::ParseException;
use super::parse_exception;
use super::query_parser_base::Conjunction::{CONJ_AND, CONJ_NONE, CONJ_OR};
use super::query_parser_base::Modifier::{MOD_NONE, MOD_NOT, MOD_REQ};
use super::query_parser_base::{
  BareTokenKind, ClassicQueryParser, Conjunction, Modifier, QueryParserBase,
};
use super::query_parser_constants::*;
use super::query_parser_token_manager::QueryParserTokenManager;
use super::token::Token;
use super::token_mgr_error::TokenMgrError;
use crate::core::analysis::analyzer::AnalyzerEnum;
use crate::core::search::boolean_clause::BooleanClause;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::{LuceneError, Result};

const AUTO_GENERATE_PHRASE_QUERIES_REQUIRES_SPLIT: &str =
  "setAutoGeneratePhraseQueries(true) is disallowed when getSplitOnWhitespace() == false";

/// Parses the [classic Lucene query syntax](crate::queryparser::classic).
/// The main entry point is [`Self::parse`]. The grammar follows Lucene's
/// JavaCC grammar in `QueryParser.jj`.
///
/// A query is a series of clauses. Prefix a clause with `+` to require it or
/// `-` to prohibit it. A field name followed by a colon selects the field
/// to search, allowing a query to span several fields. A clause can be a
/// term matching documents that contain it or a nested query in parentheses.
/// Apply a prefix to the group to require or prohibit any of a set of terms.
///
/// ```text
/// Query  ::= ( Clause )*
/// Clause ::= ["+", "-"] [<TERM> ":"] ( <TERM> | "(" Query ")" )
/// ```
///
/// The parser tries to recognize dates in term ranges. In a locale using
/// month/day/year, `date:[6/1/2005 TO 6/4/2005]` searches the `date` field
/// from 2005-06-01 through 2005-06-04. The accepted format depends on the
/// locale. To use `DateTools` conversion, configure a date resolution.
/// Use `CommonQueryParserConfiguration::set_date_resolution` for the
/// default on all fields. [`QueryParserBase::set_field_date_resolution`]
/// takes precedence for a specific field. For indexes using other date
/// encodings, implement [`ClassicQueryParser::get_range_query`].
///
/// Each parse uses a separate [`QueryParserInput`] for its mutable token
/// manager and lookahead state. Implement [`ClassicQueryParser`] to
/// customize query construction while retaining the classic syntax.
pub struct QueryParser {
  base: QueryParserBase,
  split_on_whitespace: bool,
}

impl QueryParser {
  /// Default splitting behavior before analysis.
  pub const DEFAULT_SPLIT_ON_WHITESPACE: bool = false;

  /// Creates a parser with a default field and an analyzer for query terms.
  pub fn new<F, A>(field: F, analyzer: A) -> Self
  where
    F: Into<String>,
    A: Into<AnalyzerEnum>,
  {
    Self::with_default_field(Some(field.into()), analyzer)
  }

  pub(super) fn with_default_field<A: Into<AnalyzerEnum>>(
    field: Option<String>,
    analyzer: A,
  ) -> Self {
    Self {
      base: QueryParserBase::with_default_field(field, analyzer),
      split_on_whitespace: Self::DEFAULT_SPLIT_ON_WHITESPACE,
    }
  }

  /// Sets whether analysis of whitespace-delimited text can automatically
  /// generate a phrase query from multiple terms.
  ///
  /// This behavior may be unsuitable for some languages. When disabled, phrase
  /// queries require double quotes. Automatic phrase generation requires
  /// splitting on whitespace before analysis. See
  /// [LUCENE-7533](https://issues.apache.org/jira/browse/LUCENE-7533).
  pub fn set_auto_generate_phrase_queries(&mut self, value: bool) -> Result<()> {
    if !self.split_on_whitespace && value {
      return Err(LuceneError::illegal_argument(
        AUTO_GENERATE_PHRASE_QUERIES_REQUIRES_SPLIT,
      ));
    }
    self.base.set_auto_generate_phrase_queries(value);
    Ok(())
  }

  /// Returns whether query text is split on whitespace before analysis.
  /// See [`Self::set_split_on_whitespace`].
  pub fn get_split_on_whitespace(&self) -> bool {
    self.split_on_whitespace
  }

  /// Sets whether query text is split on whitespace before analysis.
  ///
  /// The default is [`Self::DEFAULT_SPLIT_ON_WHITESPACE`]. Splitting is required
  /// when auto-generating phrase queries. See
  /// [LUCENE-7533](https://issues.apache.org/jira/browse/LUCENE-7533).
  pub fn set_split_on_whitespace(&mut self, split_on_whitespace: bool) -> Result<()> {
    if !split_on_whitespace && self.get_auto_generate_phrase_queries() {
      return Err(LuceneError::illegal_argument(
        "setSplitOnWhitespace(false) is disallowed when getAutoGeneratePhraseQueries() == true",
      ));
    }
    self.split_on_whitespace = split_on_whitespace;
    Ok(())
  }

  fn allowed_post_multi_term(token_kind: i32) -> bool {
    !matches!(token_kind, COLON | STAR | FUZZY_SLOP | CARAT | AND | OR)
  }

  /// Returns the base for configuring the analyzer and query creation.
  pub fn base_mut(&mut self) -> &mut QueryParserBase {
    &mut self.base
  }

  /// Parses a query string using the configured default field.
  pub fn parse(&self, query: &str) -> Result<Query> {
    ClassicQueryParser::parse(self, query)
  }

  /// Returns whether phrase queries are generated automatically.
  pub fn get_auto_generate_phrase_queries(&self) -> bool {
    self.base.get_auto_generate_phrase_queries()
  }
}

impl ClassicQueryParser for QueryParser {
  type Input<'a> = QueryParserInput<'a>;

  fn base(&self) -> &QueryParserBase {
    &self.base
  }

  /// Reinitializes the token manager from a new character stream and
  /// creates fresh parser state.
  fn re_init<'a>(&self, query: &'a str) -> Self::Input<'a> {
    // The token manager and its tokens borrow this query, so the state lives
    // in a fresh input. re_init resets the token manager's lexical rounds.
    let mut token_source = QueryParserTokenManager::new("");
    token_source.re_init(query);
    QueryParserInput::new(token_source, self.split_on_whitespace)
  }

  fn top_level_query(
    &self,
    field: Option<&str>,
    input: &mut Self::Input<'_>,
  ) -> Result<Option<Query>> {
    input.split_on_whitespace = self.split_on_whitespace;
    input.top_level_query(self, field)
  }
}

/// The token source and lookahead for one borrowed query string.
pub struct QueryParserInput<'query> {
  /// Token manager derived from the generated lexer.
  token_source: QueryParserTokenManager<'query>,
  // Absolute token indices remain valid after draining the deque's prefix.
  tokens: VecDeque<Token<'query>>,
  token_offset: usize,
  /// Index of the current token.
  token: usize,
  /// Index of the next token, when known.
  jj_nt: Option<usize>,
  jj_ntk: Option<i32>,
  jj_scanpos: usize,
  jj_lastpos: usize,
  jj_la: i32,
  /// Whether the parser is looking ahead.
  jj_looking_ahead: bool,
  jj_gen: i64,
  jj_la1: [i64; 25],
  jj_2_rtns: [SmallVec<JjCalls, 2>; 3],
  jj_rescan: bool,
  jj_gc: u8,
  jj_expentries: Vec<Vec<i32>>,
  jj_kind: i32,
  jj_lasttokens: [i32; 100],
  jj_endpos: usize,
  split_on_whitespace: bool,
}

impl<'query> QueryParserInput<'query> {
  // Parse a clause or a run of terms first. Later clauses may start with AND or OR. A clause can
  // take a modifier (+, - or NOT) and a field prefix before a term or a parenthesized query.
  fn conjunction(&mut self) -> Result<Conjunction> {
    let mut ret = CONJ_NONE;
    match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
      AND | OR => match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
        AND => {
          self.jj_consume_token(AND)?;
          ret = CONJ_AND;
        },
        OR => {
          self.jj_consume_token(OR)?;
          ret = CONJ_OR;
        },
        _ => {
          self.jj_la1[0] = self.jj_gen;
          self.jj_consume_token(-1)?;
          return Err(ParseException::new("", 0).into());
        },
      },
      _ => self.jj_la1[1] = self.jj_gen,
    }
    Ok(ret)
  }

  fn modifiers(&mut self) -> Result<Modifier> {
    let mut ret = MOD_NONE;
    match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
      NOT | PLUS | MINUS => match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
        PLUS => {
          self.jj_consume_token(PLUS)?;
          ret = MOD_REQ;
        },
        MINUS => {
          self.jj_consume_token(MINUS)?;
          ret = MOD_NOT;
        },
        NOT => {
          self.jj_consume_token(NOT)?;
          ret = MOD_NOT;
        },
        _ => {
          self.jj_la1[2] = self.jj_gen;
          self.jj_consume_token(-1)?;
          return Err(ParseException::new("", 0).into());
        },
      },
      _ => self.jj_la1[3] = self.jj_gen,
    }
    Ok(ret)
  }

  /// Makes sure that there are no trailing tokens after the query.
  pub fn top_level_query<P: ClassicQueryParser + ?Sized>(
    &mut self,
    parser: &P,
    field: Option<&str>,
  ) -> Result<Option<Query>> {
    if !self.split_on_whitespace && parser.base().get_auto_generate_phrase_queries() {
      return Err(LuceneError::illegal_argument(
        AUTO_GENERATE_PHRASE_QUERIES_REQUIRES_SPLIT,
      ));
    }
    let q = self.query(parser, field)?;
    self.jj_consume_token(EOF)?;
    Ok(q)
  }

  fn query<P: ClassicQueryParser + ?Sized>(
    &mut self,
    parser: &P,
    field: Option<&str>,
  ) -> Result<Option<Query>> {
    let mut clauses = Vec::new();
    let mut first_query = None;
    if self.jj_2_1(2)? {
      first_query = self.multi_term(parser, field, &mut clauses)?;
    } else {
      match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
        NOT | PLUS | MINUS | BAREOPER | LPAREN | STAR | QUOTED | TERM | PREFIXTERM | WILDTERM
        | REGEXPTERM | RANGEIN_START | RANGEEX_START | NUMBER => {
          let mods = self.modifiers()?;
          let mut q = self.clause(parser, field)?;
          // add_clause owns its query. Keep a copy only when first_query can use it.
          parser.add_clause(
            &mut clauses,
            CONJ_NONE,
            mods,
            if mods == MOD_NONE {
              q.clone()
            } else {
              q.take()
            },
          )?;
          if mods == MOD_NONE {
            first_query = q;
          }
        },
        _ => {
          self.jj_la1[4] = self.jj_gen;
          self.jj_consume_token(-1)?;
          return Err(ParseException::new("", 0).into());
        },
      }
    }

    loop {
      match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
        AND | OR | NOT | PLUS | MINUS | BAREOPER | LPAREN | STAR | QUOTED | TERM | PREFIXTERM
        | WILDTERM | REGEXPTERM | RANGEIN_START | RANGEEX_START | NUMBER => {},
        _ => {
          self.jj_la1[5] = self.jj_gen;
          break;
        },
      }

      if self.jj_2_2(2)? {
        self.multi_term(parser, field, &mut clauses)?;
      } else {
        match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          AND | OR | NOT | PLUS | MINUS | BAREOPER | LPAREN | STAR | QUOTED | TERM | PREFIXTERM
          | WILDTERM | REGEXPTERM | RANGEIN_START | RANGEEX_START | NUMBER => {
            let conj = self.conjunction()?;
            let mods = self.modifiers()?;
            let q = self.clause(parser, field)?;
            parser.add_clause(&mut clauses, conj, mods, q)?;
          },
          _ => {
            self.jj_la1[6] = self.jj_gen;
            self.jj_consume_token(-1)?;
            return Err(ParseException::new("", 0).into());
          },
        }
      }
    }

    if clauses.len() == 1 && first_query.is_some() {
      Ok(first_query)
    } else {
      parser.get_boolean_query(clauses)
    }
  }

  fn clause<P: ClassicQueryParser + ?Sized>(
    &mut self,
    parser: &P,
    field: Option<&str>,
  ) -> Result<Option<Query>> {
    let mut boost = None;
    let field_name;
    let field = if self.jj_2_3(2)? {
      match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
        TERM => {
          let field_token = self.jj_consume_token(TERM)?;
          self.jj_consume_token(COLON)?;
          field_name = QueryParserBase::unescape(field_token.image)?;
          Some(field_name.as_ref())
        },
        STAR => {
          self.jj_consume_token(STAR)?;
          self.jj_consume_token(COLON)?;
          Some("*")
        },
        _ => {
          self.jj_la1[7] = self.jj_gen;
          self.jj_consume_token(-1)?;
          return Err(ParseException::new("", 0).into());
        },
      }
    } else {
      field
    };

    let q = match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
      BAREOPER | STAR | QUOTED | TERM | PREFIXTERM | WILDTERM | REGEXPTERM | RANGEIN_START
      | RANGEEX_START | NUMBER => self.term(parser, field)?,
      LPAREN => {
        self.jj_consume_token(LPAREN)?;
        let q = self.query(parser, field)?;
        self.jj_consume_token(RPAREN)?;
        match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          CARAT => {
            self.jj_consume_token(CARAT)?;
            boost = Some(self.jj_consume_token(NUMBER)?);
          },
          _ => self.jj_la1[8] = self.jj_gen,
        }
        q
      },
      _ => {
        self.jj_la1[9] = self.jj_gen;
        self.jj_consume_token(-1)?;
        return Err(ParseException::new("", 0).into());
      },
    };
    parser.handle_boost(q, boost.map(|token| token.image))
  }

  fn term<P: ClassicQueryParser + ?Sized>(
    &mut self,
    parser: &P,
    field: Option<&str>,
  ) -> Result<Option<Query>> {
    let mut boost = None;
    let mut fuzzy_slop = None;
    let q = match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
      BAREOPER | STAR | TERM | PREFIXTERM | WILDTERM | REGEXPTERM | NUMBER => {
        let mut bare_token_kind = BareTokenKind::Term;
        let term = match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          TERM => self.jj_consume_token(TERM)?,
          STAR => {
            let term = self.jj_consume_token(STAR)?;
            bare_token_kind = BareTokenKind::Wildcard;
            term
          },
          PREFIXTERM => {
            let term = self.jj_consume_token(PREFIXTERM)?;
            bare_token_kind = BareTokenKind::Prefix;
            term
          },
          WILDTERM => {
            let term = self.jj_consume_token(WILDTERM)?;
            bare_token_kind = BareTokenKind::Wildcard;
            term
          },
          REGEXPTERM => {
            let term = self.jj_consume_token(REGEXPTERM)?;
            bare_token_kind = BareTokenKind::Regexp;
            term
          },
          NUMBER => self.jj_consume_token(NUMBER)?,
          BAREOPER => {
            let mut term = self.jj_consume_token(BAREOPER)?;
            term.image = &term.image[..1];
            self.tokens[self.token - self.token_offset] = term;
            term
          },
          _ => {
            self.jj_la1[10] = self.jj_gen;
            self.jj_consume_token(-1)?;
            return Err(ParseException::new("", 0).into());
          },
        };

        match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          CARAT | FUZZY_SLOP => match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
            CARAT => {
              self.jj_consume_token(CARAT)?;
              boost = Some(self.jj_consume_token(NUMBER)?);
              match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
                FUZZY_SLOP => fuzzy_slop = Some(self.jj_consume_token(FUZZY_SLOP)?),
                _ => self.jj_la1[11] = self.jj_gen,
              }
            },
            FUZZY_SLOP => {
              fuzzy_slop = Some(self.jj_consume_token(FUZZY_SLOP)?);
              match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
                CARAT => {
                  self.jj_consume_token(CARAT)?;
                  boost = Some(self.jj_consume_token(NUMBER)?);
                },
                _ => self.jj_la1[12] = self.jj_gen,
              }
            },
            _ => {
              self.jj_la1[13] = self.jj_gen;
              self.jj_consume_token(-1)?;
              return Err(ParseException::new("", 0).into());
            },
          },
          _ => self.jj_la1[14] = self.jj_gen,
        }

        if let (BareTokenKind::Term, Some(fuzzy_slop)) = (bare_token_kind, fuzzy_slop) {
          bare_token_kind = BareTokenKind::Fuzzy(fuzzy_slop.image);
        }
        parser.handle_bare_token_query(field, term.image, bare_token_kind)?
      },
      RANGEIN_START | RANGEEX_START => {
        let start_inc = match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          RANGEIN_START => {
            self.jj_consume_token(RANGEIN_START)?;
            true
          },
          RANGEEX_START => {
            self.jj_consume_token(RANGEEX_START)?;
            false
          },
          _ => {
            self.jj_la1[15] = self.jj_gen;
            self.jj_consume_token(-1)?;
            return Err(ParseException::new("", 0).into());
          },
        };
        let mut goop1 = match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          RANGE_GOOP => self.jj_consume_token(RANGE_GOOP)?,
          RANGE_QUOTED => self.jj_consume_token(RANGE_QUOTED)?,
          RANGE_TO => self.jj_consume_token(RANGE_TO)?,
          _ => {
            self.jj_la1[16] = self.jj_gen;
            self.jj_consume_token(-1)?;
            return Err(ParseException::new("", 0).into());
          },
        };
        self.jj_consume_token(RANGE_TO)?;
        let mut goop2 = match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          RANGE_GOOP => self.jj_consume_token(RANGE_GOOP)?,
          RANGE_QUOTED => self.jj_consume_token(RANGE_QUOTED)?,
          RANGE_TO => self.jj_consume_token(RANGE_TO)?,
          _ => {
            self.jj_la1[17] = self.jj_gen;
            self.jj_consume_token(-1)?;
            return Err(ParseException::new("", 0).into());
          },
        };
        let end_inc = match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          RANGEIN_END => {
            self.jj_consume_token(RANGEIN_END)?;
            true
          },
          RANGEEX_END => {
            self.jj_consume_token(RANGEEX_END)?;
            false
          },
          _ => {
            self.jj_la1[18] = self.jj_gen;
            self.jj_consume_token(-1)?;
            return Err(ParseException::new("", 0).into());
          },
        };
        match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          CARAT => {
            self.jj_consume_token(CARAT)?;
            boost = Some(self.jj_consume_token(NUMBER)?);
          },
          _ => self.jj_la1[19] = self.jj_gen,
        }

        let mut start_open = false;
        let mut end_open = false;
        if goop1.kind == RANGE_QUOTED {
          goop1.image = &goop1.image[1..goop1.image.len() - 1];
        } else if goop1.image == "*" {
          start_open = true;
        }
        if goop2.kind == RANGE_QUOTED {
          goop2.image = &goop2.image[1..goop2.image.len() - 1];
        } else if goop2.image == "*" {
          end_open = true;
        }
        let start = if start_open {
          None
        } else {
          Some(QueryParserBase::unescape(goop1.image)?)
        };
        let end = if end_open {
          None
        } else {
          Some(QueryParserBase::unescape(goop2.image)?)
        };
        parser.get_range_query(field, start.as_deref(), end.as_deref(), start_inc, end_inc)?
      },
      QUOTED => {
        let term = self.jj_consume_token(QUOTED)?;
        match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
          CARAT | FUZZY_SLOP => match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
            CARAT => {
              self.jj_consume_token(CARAT)?;
              boost = Some(self.jj_consume_token(NUMBER)?);
              match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
                FUZZY_SLOP => fuzzy_slop = Some(self.jj_consume_token(FUZZY_SLOP)?),
                _ => self.jj_la1[20] = self.jj_gen,
              }
            },
            FUZZY_SLOP => {
              fuzzy_slop = Some(self.jj_consume_token(FUZZY_SLOP)?);
              match self.jj_ntk.map_or_else(|| self.jj_ntk_f(), Ok)? {
                CARAT => {
                  self.jj_consume_token(CARAT)?;
                  boost = Some(self.jj_consume_token(NUMBER)?);
                },
                _ => self.jj_la1[21] = self.jj_gen,
              }
            },
            _ => {
              self.jj_la1[22] = self.jj_gen;
              self.jj_consume_token(-1)?;
              return Err(ParseException::new("", 0).into());
            },
          },
          _ => self.jj_la1[23] = self.jj_gen,
        }
        parser.handle_quoted_term(field, term.image, fuzzy_slop.map(|token| token.image))?
      },
      _ => {
        self.jj_la1[24] = self.jj_gen;
        self.jj_consume_token(-1)?;
        return Err(ParseException::new("", 0).into());
      },
    };
    parser.handle_boost(q, boost.map(|token| token.image))
  }

  /// Returns the first query when splitting on whitespace, or the entire produced query.
  fn multi_term<P: ClassicQueryParser + ?Sized>(
    &mut self,
    parser: &P,
    field: Option<&str>,
    clauses: &mut Vec<BooleanClause>,
  ) -> Result<Option<Query>> {
    let mut first_query = None;
    let text = self.jj_consume_token(TERM)?;
    let mut text = Cow::Borrowed(text.image);
    if self.split_on_whitespace {
      first_query = parser.get_field_query(field, &QueryParserBase::unescape(&text)?, false)?;
      parser.add_clause(clauses, CONJ_NONE, MOD_NONE, first_query.clone())?;
    }

    // Both lookaheads are required. The first vets the first following term
    // and the second vets the rest.
    if !(self.get_token(1)?.kind == TERM
      && QueryParser::allowed_post_multi_term(self.get_token(2)?.kind))
    {
      self.jj_consume_token(-1)?;
      return Err(ParseException::new("", 0).into());
    }
    loop {
      let following_text = self.jj_consume_token(TERM)?;
      if self.split_on_whitespace {
        let q = parser.get_field_query(
          field,
          &QueryParserBase::unescape(following_text.image)?,
          false,
        )?;
        parser.add_clause(clauses, CONJ_NONE, MOD_NONE, q)?;
      } else {
        // Build up the text to send to analysis.
        let text = text.to_mut();
        text.push(' ');
        text.push_str(following_text.image);
      }
      if !(self.get_token(1)?.kind == TERM
        && QueryParser::allowed_post_multi_term(self.get_token(2)?.kind))
      {
        break;
      }
    }

    if !self.split_on_whitespace {
      first_query = parser.get_field_query(field, &QueryParserBase::unescape(&text)?, false)?;
      parser.add_multi_term_clauses(clauses, first_query.clone());
    }
    Ok(first_query)
  }

  fn jj_2_1(&mut self, xla: i32) -> std::result::Result<bool, TokenMgrError> {
    self.jj_la = xla;
    self.jj_scanpos = self.token;
    self.jj_lastpos = self.jj_scanpos;
    let result = self.jj_3_1();
    self.jj_save(0, xla);
    match result {
      Ok(mismatch) => Ok(!mismatch),
      Err(LookaheadError::Success) => Ok(true),
      Err(LookaheadError::Token(error)) => Err(error),
    }
  }

  fn jj_2_2(&mut self, xla: i32) -> std::result::Result<bool, TokenMgrError> {
    self.jj_la = xla;
    self.jj_scanpos = self.token;
    self.jj_lastpos = self.jj_scanpos;
    let result = self.jj_3_2();
    self.jj_save(1, xla);
    match result {
      Ok(mismatch) => Ok(!mismatch),
      Err(LookaheadError::Success) => Ok(true),
      Err(LookaheadError::Token(error)) => Err(error),
    }
  }

  fn jj_2_3(&mut self, xla: i32) -> std::result::Result<bool, TokenMgrError> {
    self.jj_la = xla;
    self.jj_scanpos = self.token;
    self.jj_lastpos = self.jj_scanpos;
    let result = self.jj_3_3();
    self.jj_save(2, xla);
    match result {
      Ok(mismatch) => Ok(!mismatch),
      Err(LookaheadError::Success) => Ok(true),
      Err(LookaheadError::Token(error)) => Err(error),
    }
  }

  fn jj_3_r_multi_term_381_3_3(&mut self) -> LookaheadResult {
    if self.jj_scan_token(TERM)? {
      return Ok(true);
    }
    self.jj_looking_ahead = true;
    let jj_sem_la = (|| -> std::result::Result<bool, TokenMgrError> {
      Ok(
        self.get_token(1)?.kind == TERM
          && QueryParser::allowed_post_multi_term(self.get_token(2)?.kind),
      )
    })();
    self.jj_looking_ahead = false;
    if !jj_sem_la? || self.jj_3_r_multi_term_389_3_6() {
      return Ok(true);
    }
    if self.jj_3_r_multi_term_391_5_7()? {
      return Ok(true);
    }
    loop {
      let xsp = self.jj_scanpos;
      if self.jj_3_r_multi_term_391_5_7()? {
        self.jj_scanpos = xsp;
        break;
      }
    }
    Ok(false)
  }

  fn jj_3_r_multi_term_389_3_6(&self) -> bool {
    false
  }

  fn jj_3_r_clause_306_9_5(&mut self) -> LookaheadResult {
    if self.jj_scan_token(STAR)? {
      return Ok(true);
    }
    if self.jj_scan_token(COLON)? {
      return Ok(true);
    }
    Ok(false)
  }

  fn jj_3_r_clause_305_7_4(&mut self) -> LookaheadResult {
    if self.jj_scan_token(TERM)? {
      return Ok(true);
    }
    if self.jj_scan_token(COLON)? {
      return Ok(true);
    }
    Ok(false)
  }

  fn jj_3_2(&mut self) -> LookaheadResult {
    self.jj_3_r_multi_term_381_3_3()
  }

  fn jj_3_1(&mut self) -> LookaheadResult {
    self.jj_3_r_multi_term_381_3_3()
  }

  fn jj_3_r_multi_term_391_5_7(&mut self) -> LookaheadResult {
    self.jj_scan_token(TERM)
  }

  fn jj_3_3(&mut self) -> LookaheadResult {
    let xsp = self.jj_scanpos;
    if self.jj_3_r_clause_305_7_4()? {
      self.jj_scanpos = xsp;
      if self.jj_3_r_clause_306_9_5()? {
        return Ok(true);
      }
    }
    Ok(false)
  }

  const JJ_LA1_0: [u32; 25] = [
    0x300, 0x300, 0x1c00, 0x1c00, 0xfda7c00, 0xfda7f00, 0xfda7f00, 0x120000, 0x40000, 0xfda6000,
    0x9d22000, 0x200000, 0x40000, 0x240000, 0x240000, 0x6000000, 0x90000000, 0x90000000,
    0x60000000, 0x40000, 0x200000, 0x40000, 0x240000, 0x240000, 0xfda2000,
  ];
  const JJ_LA1_1: [u32; 25] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0,
  ];

  /// Initializes the parser state with its token manager.
  fn new(token_source: QueryParserTokenManager<'query>, split_on_whitespace: bool) -> Self {
    Self {
      token_source,
      tokens: VecDeque::from([Token::new(EOF, "")]),
      token_offset: 0,
      token: 0,
      jj_nt: None,
      jj_ntk: None,
      jj_scanpos: 0,
      jj_lastpos: 0,
      jj_la: 0,
      jj_looking_ahead: false,
      jj_gen: 0,
      jj_la1: [-1; 25],
      jj_2_rtns: std::array::from_fn(|_| SmallVec::from([JjCalls::default()])),
      jj_rescan: false,
      jj_gc: 0,
      jj_expentries: Vec::new(),
      jj_kind: -1,
      jj_lasttokens: [0; 100],
      jj_endpos: 0,
      split_on_whitespace,
    }
  }

  fn jj_consume_token(&mut self, kind: i32) -> Result<Token<'query>> {
    let old_token = self.token;
    self.token = self.next_token(self.token)?;
    self.jj_ntk = None;
    let token = self.tokens[self.token - self.token_offset];
    if token.kind == kind {
      self.jj_gen += 1;
      self.jj_gc += 1;
      if self.jj_gc > 100 {
        self.jj_gc = 0;
        let mut first_token = self.token;
        for calls in &mut self.jj_2_rtns {
          for c in calls {
            if c.r#gen < self.jj_gen {
              c.first = None;
            } else if let Some(first) = c.first {
              first_token = first_token.min(first);
            }
          }
        }
        // Release tokens no longer needed by the parser or its lookahead calls.
        self.tokens.drain(..first_token - self.token_offset);
        self.token_offset = first_token;
      }
      return Ok(token);
    }
    self.token = old_token;
    self.jj_kind = kind;
    Err(self.generate_parse_exception()?.into())
  }

  fn jj_scan_token(&mut self, kind: i32) -> LookaheadResult {
    if self.jj_scanpos == self.jj_lastpos {
      self.jj_la -= 1;
      self.jj_scanpos = self.next_token(self.jj_scanpos)?;
      self.jj_lastpos = self.jj_scanpos;
    } else {
      self.jj_scanpos += 1;
    }
    if self.jj_rescan
      && let Some(i) = self.jj_scanpos.checked_sub(self.token)
    {
      self.jj_add_error_token(kind, i);
    }
    if self.tokens[self.jj_scanpos - self.token_offset].kind != kind {
      return Ok(true);
    }
    if self.jj_la == 0 && self.jj_scanpos == self.jj_lastpos {
      return Err(LookaheadError::Success);
    }
    Ok(false)
  }

  /// Advances to the next token.
  pub fn get_next_token(&mut self) -> std::result::Result<Token<'query>, TokenMgrError> {
    self.token = self.next_token(self.token)?;
    self.jj_ntk = None;
    self.jj_gen += 1;
    Ok(self.tokens[self.token - self.token_offset])
  }

  /// Returns the token at the given distance from the current cursor.
  pub fn get_token(&mut self, index: usize) -> std::result::Result<Token<'query>, TokenMgrError> {
    let mut t = if self.jj_looking_ahead {
      self.jj_scanpos
    } else {
      self.token
    };
    for _ in 0..index {
      t = self.next_token(t)?;
    }
    Ok(self.tokens[t - self.token_offset])
  }

  fn jj_ntk_f(&mut self) -> std::result::Result<i32, TokenMgrError> {
    let next = self.token + 1;
    self.jj_nt = self.tokens.get(next - self.token_offset).map(|_| next);
    let next = match self.jj_nt {
      Some(next) => next,
      None => self.next_token(self.token)?,
    };
    let kind = self.tokens[next - self.token_offset].kind;
    self.jj_ntk = Some(kind);
    Ok(kind)
  }

  fn jj_add_error_token(&mut self, kind: i32, pos: usize) {
    if pos >= self.jj_lasttokens.len() {
      return;
    }
    if pos == self.jj_endpos + 1 {
      self.jj_lasttokens[self.jj_endpos] = kind;
      self.jj_endpos += 1;
    } else if self.jj_endpos != 0 {
      let jj_expentry = self.jj_lasttokens[..self.jj_endpos].to_vec();
      // JavaCC appends the entry when it finds an equal sequence.
      if self.jj_expentries.contains(&jj_expentry) {
        self.jj_expentries.push(jj_expentry);
      }
      if pos != 0 {
        self.jj_endpos = pos;
        self.jj_lasttokens[pos - 1] = kind;
      }
    }
  }

  /// Builds the syntax error for the current token and lookahead state.
  pub fn generate_parse_exception(&mut self) -> std::result::Result<ParseException, TokenMgrError> {
    self.jj_expentries.clear();
    let mut la1_tokens = [false; TOKEN_IMAGE.len()];
    if self.jj_kind >= 0 {
      la1_tokens[self.jj_kind as usize] = true;
      self.jj_kind = -1;
    }
    for i in 0..self.jj_la1.len() {
      if self.jj_la1[i] == self.jj_gen {
        for j in 0..32 {
          if Self::JJ_LA1_0[i] & (1 << j) != 0 {
            la1_tokens[j] = true;
          }
          if Self::JJ_LA1_1[i] & (1 << j) != 0 {
            la1_tokens[32 + j] = true;
          }
        }
      }
    }
    for (i, expected) in la1_tokens.into_iter().enumerate() {
      if expected {
        self.jj_expentries.push(vec![i as i32]);
      }
    }
    self.jj_endpos = 0;
    self.jj_rescan_token()?;
    self.jj_add_error_token(EOF, 0);

    let encountered = self
      .tokens
      .range(self.token - self.token_offset + 1..)
      .copied();
    Ok(parse_exception::initialise(
      encountered,
      &self.jj_expentries,
    ))
  }

  /// Returns the tracing state. JavaCC generated this parser with tracing disabled.
  pub fn trace_enabled(&self) -> bool {
    false
  }

  /// Enables tracing when supported by the generated parser.
  pub fn enable_tracing(&mut self) {}

  /// Disables tracing when supported by the generated parser.
  pub fn disable_tracing(&mut self) {}

  fn jj_rescan_token(&mut self) -> std::result::Result<(), TokenMgrError> {
    self.jj_rescan = true;
    for i in 0..self.jj_2_rtns.len() {
      for index in 0..self.jj_2_rtns[i].len() {
        let p = self.jj_2_rtns[i][index];
        if p.r#gen > self.jj_gen
          && let Some(first) = p.first
        {
          self.jj_la = p.arg;
          self.jj_scanpos = first;
          self.jj_lastpos = self.jj_scanpos;
          let result = match i {
            0 => self.jj_3_1(),
            1 => self.jj_3_2(),
            2 => self.jj_3_3(),
            _ => continue,
          };
          match result {
            Ok(_) => {},
            Err(LookaheadError::Success) => break,
            Err(LookaheadError::Token(error)) => {
              self.jj_rescan = false;
              return Err(error);
            },
          }
        }
      }
    }
    self.jj_rescan = false;
    Ok(())
  }

  fn jj_save(&mut self, index: usize, xla: i32) {
    let calls = &mut self.jj_2_rtns[index];
    let mut i = 0;
    while calls[i].r#gen > self.jj_gen {
      i += 1;
      if i == calls.len() {
        calls.push(JjCalls::default());
        break;
      }
    }
    calls[i].r#gen = self.jj_gen + i64::from(xla - self.jj_la);
    calls[i].first = Some(self.token);
    calls[i].arg = xla;
  }

  fn next_token(&mut self, token: usize) -> std::result::Result<usize, TokenMgrError> {
    let next = token + 1;
    if next - self.token_offset == self.tokens.len() {
      self.tokens.push_back(self.token_source.get_next_token()?);
    }
    Ok(next)
  }
}

// Each lookahead routine stores its calls in order.
#[derive(Clone, Copy, Default)]
struct JjCalls {
  r#gen: i64,
  first: Option<usize>,
  arg: i32,
}

// Lookahead returns Ok(true) for a mismatch. Reaching the lookahead limit
// on a match exits early with LookaheadError::Success. Token errors propagate.
type LookaheadResult = std::result::Result<bool, LookaheadError>;

enum LookaheadError {
  Success,
  Token(TokenMgrError),
}

impl From<TokenMgrError> for LookaheadError {
  fn from(error: TokenMgrError) -> Self {
    Self::Token(error)
  }
}
