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
use crate::core::index::filtered_terms_enum::FilteredTermsEnum;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::{
  EmptyTermsEnum, TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty,
};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::multi_term_query::{
  ConstantScoreBlendedRewrite, MultiTermQuery, MultiTermQuerySet, RewriteMethod, RewriteMethodEnum,
};
use crate::core::search::query::{Query, QueryBase, QueryWeight};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::accountable::Accountable;
use crate::core::util::bytes_ref_block_pool::BytesRefBlockPoolPosition;
use crate::core::util::bytes_ref_hash::{BytesRefHash, DirectBytesStartArray};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::ram_usage_estimator::size_of_string;
use crate::core::util::{ByteBlockPool, HasIdentity};
use crate::join::seeking_term_set_terms_enum::SeekingTermSetTermsEnum;
use std::fmt::{self, Debug, Formatter};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The collected hash and its byte pool stay together. Sorting places the original
/// term IDs in the hash's own array, preserving the IDs used to look up scores.
pub struct JoinTerms {
  hash: BytesRefHash<DirectBytesStartArray>,
  pool: ByteBlockPool,
}

impl JoinTerms {
  /// Sorts the collected terms once. Pass the same pool used to add values to the hash.
  pub fn new(mut hash: BytesRefHash<DirectBytesStartArray>, pool: ByteBlockPool) -> Result<Self> {
    hash.sort(&pool)?;
    Ok(Self { hash, pool })
  }

  pub(crate) fn size(&self) -> usize {
    self.hash.size()
  }

  pub(crate) fn ords(&self) -> &[i32] {
    &self.hash.ids[..self.size()]
  }

  pub(crate) fn get(&self, id: i32) -> Result<BytesRef<&[u8]>> {
    Ok(self.bytes(&self.position(id)?))
  }

  pub(super) fn position(&self, id: i32) -> Result<BytesRefBlockPoolPosition> {
    self.hash.get(id, &self.pool)
  }

  pub(super) fn bytes(&self, position: &BytesRefBlockPoolPosition) -> BytesRef<&[u8]> {
    BytesRef {
      bytes: self.pool.get_buffer(position.block_index),
      offset: position.offset,
      length: position.length,
    }
  }
}

impl Debug for JoinTerms {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.debug_struct("JoinTerms")
      .field("size", &self.size())
      .finish_non_exhaustive()
  }
}

impl Accountable for JoinTerms {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok((size_of::<Self>() as i64).saturating_add(self.hash.ram_bytes_used_with_pool(&self.pool)?))
  }
}

/// Matches documents containing one or more of the collected terms in the specified field.
#[derive(Clone)]
pub struct TermsQuery {
  id: Identity,
  field: String,
  rewrite_method: RewriteMethodEnum,
  terms: Arc<JoinTerms>,

  // The source field and query identify the collected term set for equality and hashing.
  from_field: String,
  from_query: Box<Query>,
  // Keep the context ID rather than retaining the index readers.
  index_reader_context_id: Identity,

  // Cache the memory estimate, including the shared terms and source query.
  ram_bytes_used: i64,
}

impl TermsQuery {
  const BASE_RAM_BYTES: i64 = size_of::<Self>() as i64;

  /// Matches terms in `to_field` using the naturally ordered terms collected
  /// from the top-level reader identified by `index_reader_context_id`.
  pub(crate) fn new(
    to_field: String,
    terms: Arc<JoinTerms>,
    from_field: String,
    from_query: Box<Query>,
    index_reader_context_id: Identity,
  ) -> Result<Self> {
    let rewrite_method = ConstantScoreBlendedRewrite.into();
    let ram_bytes_used = Self::BASE_RAM_BYTES
      .saturating_add(size_of_string(&to_field))
      .saturating_add(size_of_string(&from_field))
      .saturating_add(from_query.ram_bytes_used()?)
      .saturating_add(terms.ram_bytes_used()?);
    Ok(Self {
      id: Identity::new(),
      field: to_field,
      rewrite_method,
      terms,
      from_field,
      from_query,
      index_reader_context_id,
      ram_bytes_used,
    })
  }

  pub(crate) fn get_rewrite_method(&self) -> &RewriteMethodEnum {
    &self.rewrite_method
  }
}

impl QueryBase for TermsQuery {
  type Weight<IRC, SIM>
    = QueryWeight<IRC, SIM>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static;

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    visitor.visit_leaf(self.into())
  }

  fn to_string(&self, _field: &str) -> Result<String> {
    Ok(format!(
      "TermsQuery{{field={}fromQuery={}}}",
      self.field,
      self.from_query.to_string(&self.field)?
    ))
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
    IndexSearcher<IRC, SIM>: Sync,
  {
    Err(LuceneError::unsupported_operation(""))
  }

  fn rewrite<IRC, SIM>(&self, searcher: &IndexSearcher<IRC, SIM>) -> Result<Option<Query>>
  where
    SIM: Similarity,
    IRC: IndexReaderContext + 'static,
    IndexSearcher<IRC, SIM>: Sync,
  {
    self.rewrite_method.rewrite(searcher, self).map(Some)
  }
}

impl MultiTermQuery for TermsQuery {
  fn get_field(&self) -> &str {
    &self.field
  }

  type TermsEnum<T>
    = TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty<
    FilteredTermsEnum<T::TermsEnum, SeekingTermSetTermsEnum>,
  >
  where
    T: Terms;

  fn get_terms_enum<T: Terms + Clone>(&self, terms: T) -> Result<Self::TermsEnum<T>> {
    use TermsEnumWithUnsupportedPostingsAndAttributesWithEmpty::{
      WithPostingsAndAttributes, WithoutPostingsAndAttributes,
    };
    if self.terms.size() == 0 {
      return Ok(WithoutPostingsAndAttributes(EmptyTermsEnum));
    }
    Ok(WithPostingsAndAttributes(SeekingTermSetTermsEnum::new(
      terms.iterator()?,
      self.terms.clone(),
    )?))
  }

  fn get_terms_count(&self) -> i64 {
    self.terms.size() as i64
  }

  fn to_query(&self) -> Query {
    MultiTermQuerySet::from(self.clone()).into()
  }
}

impl Debug for TermsQuery {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.write_str(&self.to_string("").map_err(|_| fmt::Error)?)
  }
}

impl PartialEq for TermsQuery {
  fn eq(&self, other: &Self) -> bool {
    if std::ptr::eq(self, other) {
      return true;
    }
    self.rewrite_method == other.rewrite_method
      && self.field == other.field
      && self.from_field == other.from_field
      && self.from_query == other.from_query
      && self.index_reader_context_id == other.index_reader_context_id
  }
}

impl Eq for TermsQuery {}

impl Hash for TermsQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    std::any::type_name::<Self>().hash(state);
    self.field.hash(state);
    self.from_field.hash(state);
    self.from_query.hash(state);
    self.index_reader_context_id.hash(state);
  }
}

impl Accountable for TermsQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(self.ram_bytes_used)
  }
}

impl HasIdentity for TermsQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}
