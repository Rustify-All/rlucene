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
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::NO_MORE_DOCS;
use crate::core::util::access::ByteSource;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Presents sorted DocValues as a sorted set with one ordinal per document that
/// has a value. Successful document advances cache that ordinal for `next_ord`.
pub struct SingletonSortedSetDocValues<S> {
  pub(crate) inner: Option<S>,
  ord: i64,
}

impl<S> SingletonSortedSetDocValues<S>
where
  S: SortedDocValues,
{
  fn inner_ref(&self) -> Result<&S> {
    self
      .inner
      .as_ref()
      .ok_or_else(|| LuceneError::illegal_state("wrapped SortedDocValues is not available"))
  }

  fn inner_mut(&mut self) -> Result<&mut S> {
    self
      .inner
      .as_mut()
      .ok_or_else(|| LuceneError::illegal_state("wrapped SortedDocValues is not available"))
  }

  /// Takes ownership of a sorted cursor that is still before its first document.
  pub fn new(inner: S) -> Result<Self> {
    if inner.doc_id() != -1 {
      return Err(LuceneError::illegal_state(format!(
        "iterator has already been used: docID={}",
        inner.doc_id()
      )));
    }
    Ok(Self {
      inner: Some(inner),
      ord: -1,
    })
  }

  /// Takes the wrapped values before iteration begins. Returns an error if
  /// the iterator has advanced or the values have already been taken.
  pub fn get_sorted_doc_values(&mut self) -> Result<S> {
    let inner = self.inner_ref()?;
    if inner.doc_id() != -1 {
      return Err(LuceneError::illegal_state(format!(
        "iterator has already been used: docID={}",
        inner.doc_id()
      )));
    }
    self
      .inner
      .take()
      .ok_or_else(|| LuceneError::illegal_state("wrapped SortedDocValues is not available"))
  }
}

impl<S> crate::core::search::doc_id_set_iterator::DocIdSetIteratorExtensions
  for SingletonSortedSetDocValues<S>
where
  S: SortedDocValues,
{
}
impl<S> crate::core::search::doc_id_set_iterator::BitSetIteratorAccess
  for SingletonSortedSetDocValues<S>
where
  S: SortedDocValues,
{
}

impl<S> DocIdSetIterator for SingletonSortedSetDocValues<S>
where
  S: SortedDocValues,
{
  fn doc_id(&self) -> i32 {
    self.inner.as_ref().map_or(-1, |inner| inner.doc_id())
  }

  #[inline(always)]
  fn next_doc(&mut self) -> Result<i32> {
    let inner = self.inner_mut()?;
    let doc_id = inner.next_doc()?;
    if doc_id != NO_MORE_DOCS {
      self.ord = inner.ord_value()? as i64;
    }
    Ok(doc_id)
  }

  fn advance(&mut self, target: i32) -> Result<i32> {
    let inner = self.inner_mut()?;
    let doc_id = inner.advance(target)?;
    if doc_id != NO_MORE_DOCS {
      self.ord = inner.ord_value()? as i64;
    }
    Ok(doc_id)
  }

  fn cost(&self) -> Result<i64> {
    self.inner_ref()?.cost()
  }
}

impl<S> DocValuesIterator for SingletonSortedSetDocValues<S>
where
  S: SortedDocValues,
{
  fn advance_exact(&mut self, target: i32) -> Result<bool> {
    let inner = self.inner_mut()?;
    if inner.advance_exact(target)? {
      self.ord = inner.ord_value()? as i64;
      Ok(true)
    } else {
      Ok(false)
    }
  }
}

impl<S> SortedSetDocValues for SingletonSortedSetDocValues<S>
where
  S: SortedDocValues,
{
  type OrdValue<'a>
    = S::OrdValue<'a>
  where
    Self: 'a;

  fn next_ord(&mut self) -> Result<i64> {
    Ok(self.ord)
  }

  fn doc_value_count(&mut self) -> Result<i32> {
    Ok(1)
  }

  fn lookup_ord(&mut self, ord: i64) -> Result<Self::OrdValue<'_>> {
    // A single-valued field cannot have more distinct values than documents, so its ordinals
    // fit in i32.
    self.inner_mut()?.lookup_ord(ord as i32)
  }

  fn get_value_count(&self) -> Result<i64> {
    Ok(self.inner_ref()?.get_value_count()? as i64)
  }

  fn lookup_term<BS: ByteSource>(&mut self, key: &BytesRef<BS>) -> Result<i64> {
    Ok(self.inner_mut()?.lookup_term(key)? as i64)
  }

  type TermsEnum<'a>
    = S::TermsEnum<'a>
  where
    S: 'a;

  fn terms_enum(&mut self) -> Result<Self::TermsEnum<'_>> {
    self.inner_mut()?.terms_enum()
  }

  fn is_single_valued(&self) -> bool {
    true
  }

  type SortedDocValues = S;

  fn get_sorted_doc_values(&mut self) -> Result<Self::SortedDocValues> {
    self.get_sorted_doc_values()
  }
}
