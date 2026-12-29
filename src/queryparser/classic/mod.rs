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
//! The classic Lucene query parser, based on Lucene's JavaCC grammar.
//!
//! Use [`QueryParser`](query_parser::QueryParser) to parse text or implement
//! [`ClassicQueryParser`](query_parser_base::ClassicQueryParser) to customize
//! query construction. See [`flexible`](super::flexible) for shared settings.
//! [`token::Token`] represents a token of the query syntax, distinct from
//! the terms produced by an analyzer.
//!
//! # Query parser syntax
//!
//! - [Overview](#overview), [terms](#terms) and [fields](#fields)
//! - [Term modifiers](#term-modifiers) including [wildcards](#wildcard-searches),
//!   [regular expressions](#regular-expression-searches), [fuzzy matches](#fuzzy-searches),
//!   [proximity](#proximity-searches), [ranges](#range-searches) and [boosts](#boosting-a-term)
//! - [Boolean operators](#boolean-operators) including [OR](#or), [AND](#and),
//!   [required](#required), [NOT](#not) and [prohibited](#prohibited) clauses
//! - [Grouping](#grouping), [field grouping](#field-grouping) and
//!   [escaping special characters](#escaping-special-characters)
//!
//! ## Overview
//!
//! [`QueryParser`](query_parser::QueryParser) interprets text as a Lucene
//! [`Query`](crate::core::search::query::Query). This guide describes Lucene
//! 10.1 syntax. Syntax can change between releases. For other versions,
//! consult the `docs/queryparsersyntax.html` distributed with that version.
//!
//! When choosing between parsing text and constructing queries directly,
//! consider how each input is produced.
//!
//! 1. Use the parser for text entered by people. Programs that generate
//!    query strings to parse should generally construct queries through the API.
//! 2. Add untokenized fields directly. An analyzer turns human text into terms.
//!    For programmatically generated values such as dates and keywords,
//!    generate the query clauses consistently with the indexed values.
//! 3. On a search form, parse free text and use the query API for date ranges,
//!    keywords and other structured values. For a field with a limited set of
//!    choices, add the value selected from a drop-down menu as a `TermQuery`
//!    clause.
//!
//! ## Terms
//!
//! Queries consist of terms and operators. A single term is one word, such
//! as `test` or `hello`. A phrase is a group of words enclosed in double quotes,
//! such as `"hello dolly"`. Combine terms using Boolean operators to form more
//! complex queries.
//!
//! Use the same analyzer for query terms and phrases as for indexing. Check
//! that its transformations preserve the terms you intend to search for.
//!
//! ## Fields
//!
//! Field names and the default field depend on the application. Prefix a
//! term with a field name and a colon to search that field. For example,
//! suppose an index has `title` and `text` fields and the default is `text`.
//! To find a document titled “The Right Way” containing “don't go this way”,
//! both of these queries look for the title phrase and the word `go`.
//!
//! ```text
//! title:"The Right Way" AND text:go
//! title:"The Right Way" AND go
//! ```
//!
//! A field prefix applies only to the next term. In `title:The Right Way`,
//! only `The` targets the title. The words `Right` and `Way` use the default
//! `text` field.
//!
//! ## Term modifiers
//!
//! ### Wildcard searches
//!
//! Use wildcards within single terms. Quoted phrases do not expand them.
//!
//! - `?` replaces one character. The query `te?t` matches `text` and `test`.
//! - `*` replaces zero or more characters. The query `test*` matches `test`,
//!   `tests` and `tester`. A wildcard can also appear in the middle, as in `te*t`.
//!
//! By default, neither `*` nor `?` may start a search term.
//!
//! ### Regular expression searches
//!
//! Enclose a pattern in forward slashes. For example, `/[mb]oat/` finds
//! documents containing `moat` or `boat`. Syntax may change between releases.
//! See [`RegExp`](crate::core::util::automation::reg_exp::RegExp) for the
//! supported syntax.
//!
//! ### Fuzzy searches
//!
//! Append `~` to a single word for a fuzzy search based on Damerau-Levenshtein
//! distance. For example, `roam~` finds similar spellings such as `foam` and
//! `roams`. An optional maximum edit distance ranges from 0 to 2 and defaults
//! to 2. Use `roam~1` to allow one edit. The classic grammar still accepts
//! the deprecated floating-point similarity syntax for values below 1.
//!
//! ### Proximity searches
//!
//! Append a tilde and a distance to a phrase. For example,
//! `"jakarta apache"~10` looks for the words `jakarta` and `apache` within
//! ten positions of each other, subject to phrase slop.
//!
//! ### Range searches
//!
//! Ranges match field terms between a lower and an upper bound in
//! lexicographic order. Square brackets include the corresponding bound
//! and curly braces exclude it.
//!
//! - `mod_date:[20020101 TO 20030101]` includes both `20020101` and `20030101`.
//! - Ranges work for other fields too. The query `title:{Aida TO Carmen}`
//!   matches titles between `Aida` and `Carmen`, excluding both endpoints.
//!
//! ### Boosting a term
//!
//! Lucene ranks matching documents using the terms found. Append a caret
//! and a numeric factor to give a term more or less influence on relevance.
//! For example, change `jakarta apache` to `jakarta^4 apache` to give more
//! weight to documents containing `jakarta`. Phrases can also be boosted,
//! as in `"jakarta apache"^4 "Apache Lucene"`. The default factor is 1.
//! A positive factor below 1, such as 0.2, reduces the term's weight.
//!
//! ## Boolean operators
//!
//! Combine terms with `AND`, `+`, `OR`, `NOT` and `-`. Spell operator words
//! in uppercase.
//!
//! ### OR
//!
//! The default operator between terms is `OR` (also written `||`). It matches
//! documents containing either term, corresponding to a set union. These
//! queries find the phrase “jakarta apache” or the word “jakarta”.
//!
//! ```text
//! "jakarta apache" jakarta
//! "jakarta apache" OR jakarta
//! ```
//!
//! ### AND
//!
//! `AND` (also written `&&`) requires both terms anywhere in the same
//! document, corresponding to a set intersection. For example,
//! `"jakarta apache" AND "Apache Lucene"` requires both phrases.
//!
//! ### Required
//!
//! Prefix a term with `+` to require it somewhere in the field. In
//! `+jakarta lucene`, a document must contain `jakarta` and may contain `lucene`.
//!
//! ### NOT
//!
//! `NOT` (also written `!`) excludes documents containing the following
//! term, corresponding to a set difference. For example,
//! `"jakarta apache" NOT "Apache Lucene"` includes the first phrase and
//! excludes the second. A purely negative query such as `NOT "jakarta apache"`
//! returns no results.
//!
//! ### Prohibited
//!
//! Prefix a term with `-` to exclude documents containing it. The query
//! `"jakarta apache" -"Apache Lucene"` requires the first phrase and
//! excludes the second.
//!
//! ## Grouping
//!
//! Parentheses group clauses into subqueries so you can control the Boolean
//! logic. The query `(jakarta OR apache) AND website` requires `website` and
//! at least one of `jakarta` and `apache`.
//!
//! ## Field grouping
//!
//! Apply a field prefix to a parenthesized group to search a single field
//! for several clauses. The query `title:(+return +"pink panther")` requires
//! both the word `return` and the phrase `"pink panther"` in the title.
//!
//! ## Escaping special characters
//!
//! The query syntax uses these special characters and operators.
//!
//! ```text
//! + - && || ! ( ) { } [ ] ^ " ~ * ? : \ /
//! ```
//!
//! Prefix each special character with a backslash to escape it. To search
//! for `(1+1):2`, use `\(1\+1\)\:2`.

mod date_range;
pub mod multi_field_query_parser;
mod parse_exception;
pub mod query_parser;
pub mod query_parser_base;
pub mod query_parser_constants;
pub mod query_parser_token_manager;
pub mod token;
pub mod token_mgr_error;

/// A parse error reported by the classic query parser.
///
/// Call [`query_parser::QueryParserInput::generate_parse_exception`] to
/// generate a diagnostic from the current token and expected sequences.
/// For other errors, [`ParseException::new`] takes a message and position.
pub use crate::core::util::error::parse::Parse as ParseException;
