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
use super::{
  IntervalIterator, IntervalMatchesIterator, IntervalQuery, IntervalsSource, IntervalsSourceEnum,
  LRPosting, NO_MORE_INTERVALS,
};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::{ALL, PAYLOADS, PostingsEnum};
use crate::core::index::term::Term;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::dummy::dummy_matches_iterator::DummyMatchesIterator;
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::search::phrase_query::term_positions_cost;
use crate::core::search::query::Query;
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

// A field can store payloads while an individual posting has no payload.
pub(super) type Predicate = Arc<dyn Fn(Option<&[u8]>) -> bool + Send + Sync>;

#[derive(Clone)]
pub struct PayloadFilteredTermIntervalsSource {
  term: BytesRef<Vec<u8>>,
  filter: Predicate,
}

impl PayloadFilteredTermIntervalsSource {
  pub(super) fn new(term: BytesRef<Vec<u8>>, filter: Predicate) -> Self {
    Self { term, filter }
  }

  fn intervals_from_terms_enum<TE: TermsEnum>(
    &self,
    te: &mut TE,
  ) -> Result<PayloadFilteredTermIntervalIterator<TE::PostingsEnum>> {
    let postings = te.postings_with_flags(None, PAYLOADS as i32)?;
    let match_cost = term_positions_cost(te)?;
    Ok(PayloadFilteredTermIntervalIterator {
      postings: Box::new(postings),
      match_cost,
      term: self.term.clone(),
      filter: self.filter.clone(),
      pos: -1,
      upto: 0,
    })
  }

  fn matches_from_terms_enum<TE: TermsEnum>(
    &self,
    te: &mut TE,
    doc: i32,
  ) -> Result<Option<PayloadFilteredTermIntervalMatchesIterator<TE::PostingsEnum>>> {
    let mut postings = te.postings_with_flags(None, ALL as i32)?;
    if postings.advance(doc)? != doc {
      return Ok(None);
    }
    let upto = postings.freq()?;
    Ok(Some(PayloadFilteredTermIntervalMatchesIterator {
      postings: Box::new(postings),
      filter: self.filter.clone(),
      upto,
      pos: -1,
    }))
  }

  pub(super) fn description(&self) -> Result<String> {
    Ok(format!(
      "PAYLOAD_FILTERED({})",
      Term::get_string(&self.term)?
    ))
  }
}

impl IntervalsSource for PayloadFilteredTermIntervalsSource {
  type Iter<LR: LeafReader> = PayloadFilteredTermIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = PayloadFilteredTermIntervalMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    let Some(terms) = ctx.reader().terms(field)? else {
      return Ok(None);
    };
    if !terms.has_positions() {
      return Err(LuceneError::illegal_argument(format!(
        "Cannot create an IntervalIterator over field {field} because it has no indexed positions"
      )));
    }
    if !terms.has_payloads() {
      return Err(LuceneError::illegal_argument(format!(
        "Cannot create a payload-filtered iterator over field {field} because it has no indexed payloads"
      )));
    }
    let mut te = terms.iterator()?;
    if !te.seek_exact(&self.term)? {
      return Ok(None);
    }
    Ok(Some(self.intervals_from_terms_enum(&mut te)?))
  }

  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    let Some(terms) = ctx.reader().terms(field)? else {
      return Ok(None);
    };
    if !terms.has_positions() {
      return Err(LuceneError::illegal_argument(format!(
        "Cannot create an IntervalIterator over field {field} because it has no indexed positions"
      )));
    }
    if !terms.has_payloads() {
      return Err(LuceneError::illegal_argument(format!(
        "Cannot create a payload-filtered iterator over field {field} because it has no indexed payloads"
      )));
    }
    let mut te = terms.iterator()?;
    if !te.seek_exact(&self.term)? {
      return Ok(None);
    }
    self.matches_from_terms_enum(&mut te, doc)
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    let query = IntervalQuery::new(field, self.clone())?;
    visitor.consume_terms((&query).into(), &[Term::new(field, self.term.clone())])
  }

  fn min_extent(&self) -> i32 {
    1
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::Payload(self.clone())])
  }
}

impl Hash for PayloadFilteredTermIntervalsSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.term.hash(state);
  }
}

impl PartialEq for PayloadFilteredTermIntervalsSource {
  fn eq(&self, other: &Self) -> bool {
    self.term == other.term
  }
}

impl Eq for PayloadFilteredTermIntervalsSource {}

pub struct PayloadFilteredTermIntervalIterator<P> {
  postings: Box<P>,
  match_cost: f32,
  term: BytesRef<Vec<u8>>,
  filter: Predicate,
  pos: i32,
  upto: i32,
}

impl<P> DocIdSetIteratorExtensions for PayloadFilteredTermIntervalIterator<P> {}
impl<P> BitSetIteratorAccess for PayloadFilteredTermIntervalIterator<P> {}

impl<P: PostingsEnum> DocIdSetIterator for PayloadFilteredTermIntervalIterator<P> {
  fn doc_id(&self) -> i32 {
    self.postings.doc_id()
  }

  fn next_doc(&mut self) -> Result<i32> {
    let doc = self.postings.next_doc()?;
    self.reset()?;
    Ok(doc)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let doc = self.postings.advance(target)?;
    self.reset()?;
    Ok(doc)
  }

  fn cost(&self) -> Result<i64> {
    self.postings.cost()
  }
}

impl<P: PostingsEnum> IntervalIterator for PayloadFilteredTermIntervalIterator<P> {
  fn start(&self) -> Result<i32> {
    Ok(self.pos)
  }

  fn end(&self) -> Result<i32> {
    Ok(self.pos)
  }

  fn gaps(&self) -> Result<i32> {
    Ok(0)
  }

  fn next_interval(&mut self) -> Result<i32> {
    loop {
      if self.upto <= 0 {
        self.pos = NO_MORE_INTERVALS;
        return Ok(self.pos);
      }
      self.upto -= 1;
      self.pos = self.postings.next_position()?;
      let payload = self.postings.get_payload()?;
      let payload = payload.as_ref().map(|bytes| bytes.as_bytes_ref());
      if (self.filter)(payload.as_ref().map(|bytes| bytes.as_byte_slice())) {
        return Ok(self.pos);
      }
    }
  }

  fn match_cost(&self) -> f32 {
    self.match_cost
  }
}

impl<P: PostingsEnum> PayloadFilteredTermIntervalIterator<P> {
  fn reset(&mut self) -> Result<()> {
    if self.postings.doc_id() == NO_MORE_DOCS {
      self.upto = -1;
      self.pos = NO_MORE_INTERVALS;
    } else {
      self.upto = self.postings.freq()?;
      self.pos = -1;
    }
    Ok(())
  }
}

impl<P: PostingsEnum> Display for PayloadFilteredTermIntervalIterator<P> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    let term = Term::get_string(&self.term).map_err(|_| fmt::Error)?;
    write!(
      f,
      "{term}:{}:[{}->{}]",
      self.doc_id(),
      self.start().map_err(|_| fmt::Error)?,
      self.end().map_err(|_| fmt::Error)?
    )
  }
}

pub struct PayloadFilteredTermIntervalMatchesIterator<P> {
  postings: Box<P>,
  filter: Predicate,
  upto: i32,
  pos: i32,
}

impl<P: PostingsEnum> IntervalMatchesIterator for PayloadFilteredTermIntervalMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    Ok(0)
  }

  fn width(&self) -> Result<i32> {
    Ok(1)
  }
}

impl<P: PostingsEnum> MatchesIterator for PayloadFilteredTermIntervalMatchesIterator<P> {
  type SubMatches<'a>
    = DummyMatchesIterator
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    loop {
      if self.upto <= 0 {
        self.pos = NO_MORE_INTERVALS;
        return Ok(false);
      }
      self.upto -= 1;
      self.pos = self.postings.next_position()?;
      let payload = self.postings.get_payload()?;
      let payload = payload.as_ref().map(|bytes| bytes.as_bytes_ref());
      if (self.filter)(payload.as_ref().map(|bytes| bytes.as_byte_slice())) {
        return Ok(true);
      }
    }
  }

  fn start_position(&self) -> Result<i32> {
    Ok(self.pos)
  }

  fn end_position(&self) -> Result<i32> {
    Ok(self.pos)
  }

  fn start_offset(&self) -> Result<i32> {
    self.postings.start_offset()
  }

  fn end_offset(&self) -> Result<i32> {
    self.postings.end_offset()
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    Ok(None)
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    Err(LuceneError::unsupported_operation(""))
  }
}
