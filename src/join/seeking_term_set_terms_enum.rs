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
use crate::core::index::terms_enum::TermsEnum;
use crate::core::util::bytes_ref_block_pool::BytesRefBlockPoolPosition;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::join::terms_query::JoinTerms;
use std::borrow::Cow;
use std::sync::Arc;

/// A filtered terms enumeration that uses a
/// [`BytesRefHash`](crate::core::util::bytes_ref_hash::BytesRefHash) as a filter.
pub struct SeekingTermSetTermsEnum {
  terms: Arc<JoinTerms>,
  last_element: usize,
  last_term: BytesRefBlockPoolPosition,
  spare: BytesRef<Vec<u8>>,
  seek_term: Option<BytesRefBlockPoolPosition>,
  upto: usize,
}

impl SeekingTermSetTermsEnum {
  /// Filters `tenum` by a non-empty set of sorted join terms.
  pub fn new<T: TermsEnum>(tenum: T, terms: Arc<JoinTerms>) -> Result<FilteredTermsEnum<T, Self>> {
    let upto = 0;
    let last_element = terms.size().checked_sub(1).ok_or_else(|| {
      LuceneError::array_index_out_of_bounds("index out of bounds: index=-1 length=0")
    })?;
    let last_term = terms.position(terms.ords()[last_element])?;
    let seek_term = Some(terms.position(terms.ords()[upto])?);
    Ok(FilteredTermsEnum::new(
      tenum,
      Self {
        terms,
        last_element,
        last_term,
        spare: BytesRef::new(),
        seek_term,
        upto,
      },
    ))
  }
}

impl FilteredTermsEnumBase for SeekingTermSetTermsEnum {
  fn next_seek_term(
    &mut self,
    _current_term: Option<&BytesRef<&[u8]>>,
  ) -> Result<Option<Cow<'_, BytesRef<Vec<u8>>>>> {
    let Some(temp) = self.seek_term.take() else {
      return Ok(None);
    };
    // Only the seek target needs a Vec-backed view. Comparisons borrow the pool directly.
    self
      .spare
      .copy_from_slice(self.terms.bytes(&temp).as_byte_slice());
    Ok(Some(Cow::Borrowed(&self.spare)))
  }

  fn accept(&mut self, term: &BytesRef<&[u8]>, _ord: i64) -> Result<AcceptStatus> {
    if term.compare_to(&self.terms.bytes(&self.last_term)).is_gt() {
      return Ok(AcceptStatus::End);
    }

    let ords = self.terms.ords();
    let current_term = self.terms.get(ords[self.upto])?;
    if term.compare_to(&current_term).is_eq() {
      if self.upto == self.last_element {
        return Ok(AcceptStatus::Yes);
      }
      self.upto += 1;
      self.seek_term = Some(self.terms.position(ords[self.upto])?);
      return Ok(AcceptStatus::YesAndSeek);
    }
    if self.upto == self.last_element {
      return Ok(AcceptStatus::No);
    }

    // Our current term doesn't match the given term.
    let cmp = loop {
      // We may be behind the given term by more than one step. Keep incrementing
      // until we're the same or higher.
      if self.upto == self.last_element {
        return Ok(AcceptStatus::No);
      }
      // Typically the terms dictionary is a superset of the query's terms, so
      // skipping many query terms is unusual. Don't do a binary search here.
      self.upto += 1;
      let seek_term = self.seek_term.insert(self.terms.position(ords[self.upto])?);
      let cmp = self.terms.bytes(seek_term).compare_to(term);
      if !cmp.is_lt() {
        break cmp;
      }
    };
    if cmp.is_eq() {
      if self.upto == self.last_element {
        return Ok(AcceptStatus::Yes);
      }
      self.upto += 1;
      self.seek_term = Some(self.terms.position(ords[self.upto])?);
      Ok(AcceptStatus::YesAndSeek)
    } else {
      Ok(AcceptStatus::NoAndSeek)
    }
  }
}
