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

use crate::core::index::index_reader::IndexReader;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::dummy::dummy_matches_iterator::DummyMatchesIterator;
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::search::query::Query;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::queries::intervals::{
  IntervalIterator, IntervalMatchesIterator, IntervalsSource, IntervalsSourceEnum,
  NO_MORE_INTERVALS,
};
use std::sync::Arc;

/// A mock interval source that will only return a constant position for all documents.
/// Rust Eq must remain reflexive, unlike this mock's Java equals implementation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OneTimeIntervalSource;

impl IntervalsSource for OneTimeIntervalSource {
  type Iter<LR: LeafReader> = OneTimeIntervalIterator;
  type Matches<LR: LeafReader> = OneTimeIntervalMatchesIterator;

  fn intervals<LR: LeafReader>(
    &self,
    _field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    Ok(Some(OneTimeIntervalIterator {
      doc: -1,
      flag: false,
      max_doc: ctx.reader().max_doc()?,
    }))
  }

  fn matches<LR: LeafReader>(
    &self,
    _field: &str,
    _ctx: &LeafReaderContext<LR>,
    _doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    Ok(Some(OneTimeIntervalMatchesIterator { next: true }))
  }

  fn visit<QV: QueryVisitor>(&self, _field: &str, _visitor: &mut QV) -> Result<()> {
    Ok(())
  }

  fn min_extent(&self) -> i32 {
    0
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::OneTime(Box::new(self.clone()))])
  }
}

impl OneTimeIntervalSource {
  pub(crate) fn description(&self) -> Result<String> {
    Ok(String::new())
  }
}

pub struct OneTimeIntervalIterator {
  doc: i32,
  flag: bool,
  max_doc: i32,
}

impl IntervalIterator for OneTimeIntervalIterator {
  fn start(&self) -> Result<i32> {
    Ok(0)
  }
  fn end(&self) -> Result<i32> {
    Ok(0)
  }
  fn gaps(&self) -> Result<i32> {
    Ok(0)
  }

  // Only return a valid position on the first call for each document.
  fn next_interval(&mut self) -> Result<i32> {
    assert_ne!(self.doc, NO_MORE_DOCS, "Called with docId == NO_MORE_DOCS");
    Ok(if std::mem::take(&mut self.flag) {
      self.start()?
    } else {
      NO_MORE_INTERVALS
    })
  }
  fn match_cost(&self) -> f32 {
    0.0
  }
}

impl DocIdSetIteratorExtensions for OneTimeIntervalIterator {}
impl BitSetIteratorAccess for OneTimeIntervalIterator {}
impl DocIdSetIterator for OneTimeIntervalIterator {
  fn doc_id(&self) -> i32 {
    self.doc
  }

  fn next_doc(&mut self) -> Result<i32> {
    self.doc = self.doc.wrapping_add(1);
    if self.doc >= self.max_doc {
      self.doc = NO_MORE_DOCS;
    }
    self.flag = true;
    Ok(self.doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    self.doc = target;
    if self.doc >= self.max_doc {
      self.doc = NO_MORE_DOCS;
    }
    self.flag = true;
    Ok(self.doc)
  }

  fn cost(&self) -> Result<i64> {
    Ok(0)
  }
}

impl std::fmt::Display for OneTimeIntervalIterator {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(
      f,
      "{}:[{}->{}]",
      self.doc_id(),
      self.start().map_err(|_| std::fmt::Error)?,
      self.end().map_err(|_| std::fmt::Error)?
    )
  }
}

pub struct OneTimeIntervalMatchesIterator {
  next: bool,
}

impl IntervalMatchesIterator for OneTimeIntervalMatchesIterator {
  fn gaps(&self) -> Result<i32> {
    Ok(0)
  }

  fn width(&self) -> Result<i32> {
    Ok(1)
  }
}

impl MatchesIterator for OneTimeIntervalMatchesIterator {
  type SubMatches<'a>
    = DummyMatchesIterator
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    Ok(std::mem::take(&mut self.next))
  }

  fn start_position(&self) -> Result<i32> {
    Ok(0)
  }

  fn end_position(&self) -> Result<i32> {
    Ok(0)
  }

  fn start_offset(&self) -> Result<i32> {
    Ok(0)
  }

  fn end_offset(&self) -> Result<i32> {
    Ok(0)
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    Ok(None)
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    // Java returns null. The interval cache reads that through query_for_cache.
    Err(LuceneError::unsupported_operation(
      "No query for this compound interval",
    ))
  }
}
