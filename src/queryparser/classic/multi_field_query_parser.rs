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
use std::collections::HashMap;
use std::sync::Arc;

use super::query_parser::{QueryParser, QueryParserInput};
use super::query_parser_base::{ClassicQueryParser, QueryParserBase, add_slop_to_phrase};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerEnum};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::boolean_query::Builder as BooleanQueryBuilder;
use crate::core::search::boost_query::BoostQuery;
use crate::core::search::multi_phrase_query::Builder as MultiPhraseQueryBuilder;
use crate::core::search::query::Query;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// A classic query parser that constructs queries to search multiple fields.
///
/// Use [`ClassicQueryParser::parse`] to parse one query and expand its unqualified clauses.
pub struct MultiFieldQueryParser {
  parser: QueryParser,
  fields: Vec<String>,
  boosts: HashMap<String, f32>,
}

impl MultiFieldQueryParser {
  /// Creates a parser that looks up each field in `boosts` and applies the
  /// corresponding factor to the terms in that field.
  ///
  /// For `title` and `body`, parsing `term1 term2` without boosts yields
  /// `(title:term1 body:term1) (title:term2 body:term2)`. Setting
  /// [`QueryParserBase::AND_OPERATOR`] gives
  /// `+(title:term1 body:term1) +(title:term2 body:term2)`.
  /// Both terms must then occur, each in either field. Boosting `title`
  /// by 5 and `body` by 10 gives
  /// `+(title:term1^5.0 body:term1^10.0) +(title:term2^5.0 body:term2^10.0)`.
  pub fn with_boosts<I, F, A>(fields: I, analyzer: A, boosts: HashMap<String, f32>) -> Self
  where
    I: IntoIterator<Item = F>,
    F: AsRef<str>,
    A: Into<AnalyzerEnum>,
  {
    let mut parser = Self::new(fields, analyzer);
    parser.boosts = boosts;
    parser
  }

  /// Creates a parser over the supplied fields.
  ///
  /// For title and body, two unqualified terms yield
  /// `(title:term1 body:term1) (title:term2 body:term2)`. Setting
  /// [`QueryParserBase::AND_OPERATOR`] gives
  /// `+(title:term1 body:term1) +(title:term2 body:term2)`.
  /// Both terms must appear and each may match any configured field.
  pub fn new<I, F, A>(fields: I, analyzer: A) -> Self
  where
    I: IntoIterator<Item = F>,
    F: AsRef<str>,
    A: Into<AnalyzerEnum>,
  {
    Self {
      parser: QueryParser::with_default_field(None, analyzer),
      fields: fields
        .into_iter()
        .map(|field| field.as_ref().to_owned())
        .collect(),
      boosts: HashMap::new(),
    }
  }

  /// Returns the base for configuring the analyzer and query creation.
  pub fn base_mut(&mut self) -> &mut QueryParserBase {
    self.parser.base_mut()
  }

  /// Returns whether query text is split on whitespace before analysis.
  pub fn get_split_on_whitespace(&self) -> bool {
    self.parser.get_split_on_whitespace()
  }

  /// Sets whether query text is split on whitespace before analysis.
  pub fn set_split_on_whitespace(&mut self, split_on_whitespace: bool) -> Result<()> {
    self.parser.set_split_on_whitespace(split_on_whitespace)
  }

  /// Returns whether phrase queries are generated automatically.
  pub fn get_auto_generate_phrase_queries(&self) -> bool {
    self.parser.get_auto_generate_phrase_queries()
  }

  /// Sets whether analysis of whitespace-delimited text can generate phrase queries.
  pub fn set_auto_generate_phrase_queries(&mut self, value: bool) -> Result<()> {
    self.parser.set_auto_generate_phrase_queries(value)
  }
}

impl ClassicQueryParser for MultiFieldQueryParser {
  type Input<'a> = QueryParserInput<'a>;

  fn base(&self) -> &QueryParserBase {
    self.parser.base()
  }

  fn re_init<'a>(&self, query: &'a str) -> Self::Input<'a> {
    self.parser.re_init(query)
  }

  fn top_level_query(
    &self,
    field: Option<&str>,
    input: &mut Self::Input<'_>,
  ) -> Result<Option<Query>> {
    input.top_level_query(self, field)
  }

  fn get_field_query_with_slop(
    &self,
    field: Option<&str>,
    query_text: &str,
    slop: i32,
  ) -> Result<Option<Query>> {
    if field.is_none() {
      let mut clauses = Vec::new();
      for field in &self.fields {
        if let Some(q) = self.parser.get_field_query(Some(field), query_text, true)? {
          // Look up and apply the field's boost if the caller supplied one.
          let q = self.apply_boost(q, field)?;
          clauses.push(Self::apply_slop(q, slop)?);
        }
      }
      // Stop words may leave no clauses to combine.
      return self.get_multi_field_query(clauses);
    }
    self
      .parser
      .get_field_query(field, query_text, true)?
      .map(|query| Self::apply_slop(query, slop))
      .transpose()
  }

  fn get_field_query(
    &self,
    field: Option<&str>,
    query_text: &str,
    quoted: bool,
  ) -> Result<Option<Query>> {
    if field.is_none() {
      let mut clauses = Vec::new();
      let mut field_queries = Vec::with_capacity(self.fields.len());
      let mut max_terms = 0;
      for field in &self.fields {
        let q = self
          .parser
          .get_field_query(Some(field), query_text, quoted)?;
        if let Some(q) = &q {
          if let Query::Boolean(q) = q {
            max_terms = max_terms.max(q.clauses().len());
          } else {
            max_terms = max_terms.max(1);
          }
        }
        field_queries.push(q);
      }
      for term_num in 0..max_terms {
        let mut term_clauses = Vec::new();
        for (field, field_query) in self.fields.iter().zip(&field_queries) {
          let q = match field_query {
            Some(Query::Boolean(q)) => q.clauses().get(term_num).map(|clause| &clause.query),
            // A single query, such as a TermQuery, contributes only at the first position.
            Some(q) if term_num == 0 => Some(q),
            _ => None,
          };
          if let Some(q) = q {
            // Apply the boost from the field's entry in the map.
            term_clauses.push(self.apply_boost(q.clone(), field)?);
          }
        }
        if max_terms > 1 {
          if !term_clauses.is_empty() {
            let mut builder = self.new_boolean_query();
            for term_clause in term_clauses {
              builder.add(term_clause, Occur::Should)?;
            }
            clauses.push(builder.build().into());
          }
        } else {
          clauses.extend(term_clauses);
        }
      }
      // Stop words may leave no clauses to combine.
      return self.get_multi_field_query(clauses);
    }
    self.parser.get_field_query(field, query_text, quoted)
  }

  fn get_fuzzy_query(
    &self,
    field: Option<&str>,
    term: &str,
    min_similarity: f32,
  ) -> Result<Option<Query>> {
    let Some(field) = field else {
      let mut clauses = Vec::new();
      for field in &self.fields {
        clauses.extend(self.get_fuzzy_query(Some(field), term, min_similarity)?);
      }
      return self.get_multi_field_query(clauses);
    };
    self
      .parser
      .get_fuzzy_query(Some(field), term, min_similarity)?
      .map(|query| self.apply_boost(query, field))
      .transpose()
  }

  fn get_prefix_query(&self, field: Option<&str>, term: &str) -> Result<Option<Query>> {
    let Some(field) = field else {
      let mut clauses = Vec::new();
      for field in &self.fields {
        clauses.extend(self.get_prefix_query(Some(field), term)?);
      }
      return self.get_multi_field_query(clauses);
    };
    self
      .parser
      .get_prefix_query(Some(field), term)?
      .map(|query| self.apply_boost(query, field))
      .transpose()
  }

  fn get_wildcard_query(&self, field: Option<&str>, term: &str) -> Result<Option<Query>> {
    let Some(field) = field else {
      let mut clauses = Vec::new();
      for field in &self.fields {
        clauses.extend(self.get_wildcard_query(Some(field), term)?);
      }
      return self.get_multi_field_query(clauses);
    };
    self
      .parser
      .get_wildcard_query(Some(field), term)?
      .map(|query| self.apply_boost(query, field))
      .transpose()
  }

  fn get_range_query(
    &self,
    field: Option<&str>,
    part1: Option<&str>,
    part2: Option<&str>,
    start_inclusive: bool,
    end_inclusive: bool,
  ) -> Result<Option<Query>> {
    let Some(field) = field else {
      let mut clauses = Vec::new();
      for field in &self.fields {
        clauses.extend(self.get_range_query(
          Some(field),
          part1,
          part2,
          start_inclusive,
          end_inclusive,
        )?);
      }
      return self.get_multi_field_query(clauses);
    };
    self
      .parser
      .get_range_query(Some(field), part1, part2, start_inclusive, end_inclusive)?
      .map(|query| self.apply_boost(query, field))
      .transpose()
  }

  fn get_regexp_query(&self, field: Option<&str>, term: &str) -> Result<Option<Query>> {
    let Some(field) = field else {
      let mut clauses = Vec::new();
      for field in &self.fields {
        clauses.extend(self.get_regexp_query(Some(field), term)?);
      }
      return self.get_multi_field_query(clauses);
    };
    self
      .parser
      .get_regexp_query(Some(field), term)?
      .map(|query| self.apply_boost(query, field))
      .transpose()
  }
}

impl MultiFieldQueryParser {
  fn apply_slop(query: Query, slop: i32) -> Result<Query> {
    match query {
      Query::Phrase(query) => Ok(add_slop_to_phrase(&query, slop)?.into()),
      Query::MultiPhrase(query) if query.get_slop() != slop => {
        let mut builder = MultiPhraseQueryBuilder::from_query(&query);
        builder.set_slop(slop)?;
        Ok(builder.build().into())
      },
      Query::Boost(query) => {
        let boost = query.get_boost();
        let sub_query = Self::apply_slop(query.into_inner(), slop)?;
        Ok(BoostQuery::new(sub_query, boost)?.into())
      },
      query => Ok(query),
    }
  }

  fn apply_boost(&self, query: Query, field: &str) -> Result<Query> {
    if let Some(&boost) = self.boosts.get(field) {
      Ok(BoostQuery::new(query, boost)?.into())
    } else {
      Ok(query)
    }
  }

  /// Creates a multifield query.
  // TODO: Investigate a more general approach by default, such as DisjunctionMaxQuery.
  fn get_multi_field_query(&self, queries: Vec<Query>) -> Result<Option<Query>> {
    if queries.is_empty() {
      return Ok(None); // All clause words were filtered away by the analyzer.
    }
    let mut query = self.new_boolean_query();
    for sub_query in queries {
      query.add(sub_query, Occur::Should)?;
    }
    Ok(Some(query.build().into()))
  }

  /// Parses each string in `queries` on the corresponding entry in `fields`
  /// using `analyzer`. For `x` fields, the resulting optional clauses are
  /// `(field1:query1) (field2:query2) (field3:query3) ... (fieldx:queryx)`.
  ///
  /// # Errors
  ///
  /// Returns a parse error for invalid query syntax or an illegal argument
  /// error if `queries` and `fields` differ in length.
  pub fn parse<A: Analyzer + ?Sized + 'static>(
    queries: &[&str],
    fields: &[&str],
    analyzer: &Arc<A>,
  ) -> Result<Query> {
    if queries.len() != fields.len() {
      return Err(LuceneError::illegal_argument(
        "queries.length != fields.length",
      ));
    }
    // Each field gets a fresh parser using the caller's analyzer and reuse state.
    let mut boolean_query = BooleanQueryBuilder::new();
    for (&field, &query) in fields.iter().zip(queries) {
      let qp = QueryParser::new(field, AnalyzerEnum::Custom(Box::new(Arc::clone(analyzer))));
      let q = qp.parse(query)?;
      // Parsing always returns a query on success. Defensively skip empty results.
      if !matches!(&q, Query::Boolean(query) if query.clauses().is_empty()) {
        boolean_query.add(q, Occur::Should)?;
      }
    }
    Ok(boolean_query.build().into())
  }

  /// Parses `query` on each of the supplied `fields` using `analyzer`.
  /// Choose an occurrence in `flags` for each field to make it optional,
  /// required or prohibited.
  ///
  /// ```rust
  /// # use rlucene::core::analysis::standard::standard_analyzer::StandardAnalyzer;
  /// # use rlucene::core::search::boolean_clause::Occur;
  /// # use rlucene::queryparser::classic::multi_field_query_parser::MultiFieldQueryParser;
  /// # let analyzer = std::sync::Arc::new(StandardAnalyzer::new());
  /// let fields = ["filename", "contents", "description"];
  /// let flags = [Occur::Should, Occur::Must, Occur::MustNot];
  /// let query = MultiFieldQueryParser::parse_with_flags("query", &fields, &flags, &analyzer)?;
  /// # let _ = query;
  /// # Ok::<(), rlucene::core::util::error::lucene_error::LuceneError>(())
  /// ```
  ///
  /// This builds `(filename:query) +(contents:query) -(description:query)`.
  ///
  /// # Errors
  ///
  /// Returns a parse error for invalid query syntax or an illegal argument
  /// error if `fields` and `flags` differ in length.
  pub fn parse_with_flags<A: Analyzer + ?Sized + 'static>(
    query: &str,
    fields: &[&str],
    flags: &[Occur],
    analyzer: &Arc<A>,
  ) -> Result<Query> {
    if fields.len() != flags.len() {
      return Err(LuceneError::illegal_argument(
        "fields.length != flags.length",
      ));
    }
    let mut boolean_query = BooleanQueryBuilder::new();
    for (&field, &flag) in fields.iter().zip(flags) {
      let qp = QueryParser::new(field, AnalyzerEnum::Custom(Box::new(Arc::clone(analyzer))));
      let q = qp.parse(query)?;
      // Parsing always returns a query on success. Defensively skip empty results.
      if !matches!(&q, Query::Boolean(query) if query.clauses().is_empty()) {
        boolean_query.add(q, flag)?;
      }
    }
    Ok(boolean_query.build().into())
  }

  /// Parses each string in `queries` on the corresponding entry in `fields`
  /// using `analyzer`. Choose an occurrence in `flags` for each field to
  /// make it optional, required or prohibited.
  ///
  /// ```rust
  /// # use rlucene::core::analysis::standard::standard_analyzer::StandardAnalyzer;
  /// # use rlucene::core::search::boolean_clause::Occur;
  /// # use rlucene::queryparser::classic::multi_field_query_parser::MultiFieldQueryParser;
  /// # let analyzer = std::sync::Arc::new(StandardAnalyzer::new());
  /// let queries = ["query1", "query2", "query3"];
  /// let fields = ["filename", "contents", "description"];
  /// let flags = [Occur::Should, Occur::Must, Occur::MustNot];
  /// let query = MultiFieldQueryParser::parse_queries_with_flags(
  ///     &queries, &fields, &flags, &analyzer,
  /// )?;
  /// # let _ = query;
  /// # Ok::<(), rlucene::core::util::error::lucene_error::LuceneError>(())
  /// ```
  ///
  /// This builds `(filename:query1) +(contents:query2) -(description:query3)`.
  ///
  /// # Errors
  ///
  /// Returns a parse error for invalid query syntax or an illegal argument
  /// error if `queries`, `fields` and `flags` differ in length.
  pub fn parse_queries_with_flags<A: Analyzer + ?Sized + 'static>(
    queries: &[&str],
    fields: &[&str],
    flags: &[Occur],
    analyzer: &Arc<A>,
  ) -> Result<Query> {
    if queries.len() != fields.len() || queries.len() != flags.len() {
      return Err(LuceneError::illegal_argument(
        "queries, fields, and flags array have have different length",
      ));
    }
    let mut boolean_query = BooleanQueryBuilder::new();
    for ((&field, &query), &flag) in fields.iter().zip(queries).zip(flags) {
      let qp = QueryParser::new(field, AnalyzerEnum::Custom(Box::new(Arc::clone(analyzer))));
      let q = qp.parse(query)?;
      // Parsing always returns a query on success. Defensively skip empty results.
      if !matches!(&q, Query::Boolean(query) if query.clauses().is_empty()) {
        boolean_query.add(q, flag)?;
      }
    }
    Ok(boolean_query.build().into())
  }
}
