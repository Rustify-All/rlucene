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
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::terms::{Terms, TermsPosting, get_terms};
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::double_values::DoubleValues;
use crate::core::search::double_values_source::{ConstantDoubleValues, DoubleValuesSource};
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::long_values_source::{ConstantLongValues, LongValuesSource};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::core_helper::{CoreHelper, IdentityArc};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{self, Display};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Provides associated functions for creating [`DoubleValuesSource`] and
/// [`LongValuesSource`] implementations over index reader statistics.
/// No instance is needed.
pub struct IndexReaderFunctions;

impl IndexReaderFunctions {
  /// Creates a constant value source returning [`IndexReader::doc_freq`] for the given term.
  pub fn doc_freq(term: Term) -> IndexReaderDoubleValuesSource {
    let description = format!("docFreq({term})");
    IndexReaderDoubleValuesSource::new(
      ReaderFunction::DocFreq(IdentityArc::new(Arc::new(term))),
      description,
    )
  }

  /// Creates a constant value source returning the index's [`IndexReader::max_doc`].
  pub fn max_doc() -> IndexReaderDoubleValuesSource {
    IndexReaderDoubleValuesSource::new(ReaderFunction::MaxDoc, "maxDoc()")
  }

  /// Creates a constant value source returning the index's [`IndexReader::num_docs`].
  pub fn num_docs() -> IndexReaderDoubleValuesSource {
    IndexReaderDoubleValuesSource::new(ReaderFunction::NumDocs, "numDocs()")
  }

  /// Creates a constant value source returning [`IndexReader::num_deleted_docs`].
  pub fn num_deleted_docs() -> IndexReaderDoubleValuesSource {
    IndexReaderDoubleValuesSource::new(ReaderFunction::NumDeletedDocs, "numDeletedDocs()")
  }

  /// Creates a constant value source returning [`IndexReader::get_sum_total_term_freq`] for a field.
  pub fn sum_total_term_freq<F: Into<String>>(field: F) -> SumTotalTermFreqValuesSource {
    SumTotalTermFreqValuesSource {
      field: field.into(),
    }
  }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct SumTotalTermFreqValuesSource {
  field: String,
}

impl LongValuesSource for SumTotalTermFreqValuesSource {
  type Values<LR: LeafReader> = ConstantLongValues;

  fn get_values<LR: LeafReader>(
    &self,
    _ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    Err(LuceneError::unsupported_operation(
      "IndexReaderFunction must be rewritten before use",
    ))
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = NoCacheConstantLongValuesSource;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten> {
    let value = searcher
      .get_index_reader()
      .get_sum_total_term_freq(&self.field)?;
    Ok(NoCacheConstantLongValuesSource {
      value,
      parent: self.clone(),
    })
  }
}

impl Display for SumTotalTermFreqValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "sumTotalTermFreq({})", self.field)
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for SumTotalTermFreqValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct NoCacheConstantLongValuesSource {
  value: i64,
  parent: SumTotalTermFreqValuesSource,
}

impl LongValuesSource for NoCacheConstantLongValuesSource {
  type Values<LR: LeafReader> = ConstantLongValues;

  fn get_values<LR: LeafReader>(
    &self,
    _ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    Ok(ConstantLongValues { value: self.value })
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self> {
    Ok(self.clone())
  }
}

impl Display for NoCacheConstantLongValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    Display::fmt(&self.parent, f)
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for NoCacheConstantLongValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

impl IndexReaderFunctions {
  /// Creates a value source returning [`PostingsEnum::freq`] for a term in each document.
  pub fn term_freq(term: Term) -> TermFreqDoubleValuesSource {
    TermFreqDoubleValuesSource {
      term: Arc::new(term),
    }
  }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct TermFreqDoubleValuesSource {
  term: Arc<Term>,
}

impl DoubleValuesSource for TermFreqDoubleValuesSource {
  type Values<LR: LeafReader> = Option<TermFreqDoubleValues<TermsPosting<LR::Terms>>>;

  fn get_values<LR: LeafReader>(
    &self,
    ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    let terms = get_terms(ctx.reader(), self.term.field())?;
    let mut te = terms.iterator()?;
    if !te.seek_exact(self.term.bytes())? {
      return Ok(None);
    }

    let pe = te.postings(None)?;
    Ok(Some(TermFreqDoubleValues { pe }))
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self> {
    Ok(self.clone())
  }
}

pub struct TermFreqDoubleValues<P> {
  pe: P,
}

impl<P: PostingsEnum> DoubleValues for TermFreqDoubleValues<P> {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    self.pe.freq().map(f64::from)
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    let current = self.pe.doc_id();
    if current > doc {
      return Ok(false);
    }
    Ok(current == doc || self.pe.advance(doc)? == doc)
  }
}

impl Display for TermFreqDoubleValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "termFreq({})", self.term)
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for TermFreqDoubleValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl IndexReaderFunctions {
  /// Creates a constant value source returning [`IndexReader::total_term_freq`] for a term.
  pub fn total_term_freq(term: Term) -> IndexReaderDoubleValuesSource {
    let description = format!("totalTermFreq({term})");
    IndexReaderDoubleValuesSource::new(
      ReaderFunction::TotalTermFreq(IdentityArc::new(Arc::new(term))),
      description,
    )
  }

  /// Creates a constant value source returning [`IndexReader::get_sum_doc_freq`] for a field.
  pub fn sum_doc_freq<F: Into<String>>(field: F) -> IndexReaderDoubleValuesSource {
    let field = field.into();
    let description = format!("sumDocFreq({field})");
    IndexReaderDoubleValuesSource::new(
      ReaderFunction::SumDocFreq(IdentityArc::new(field.into())),
      description,
    )
  }

  /// Creates a constant value source returning [`IndexReader::get_doc_count`] for a field.
  pub fn doc_count<F: Into<String>>(field: F) -> IndexReaderDoubleValuesSource {
    let field = field.into();
    let description = format!("docCount({field})");
    IndexReaderDoubleValuesSource::new(
      ReaderFunction::DocCount(IdentityArc::new(field.into())),
      description,
    )
  }
}

// Compare captured arguments by identity. Resolve the operation only during rewrite.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum ReaderFunction {
  DocFreq(IdentityArc<Term>),
  MaxDoc,
  NumDocs,
  NumDeletedDocs,
  TotalTermFreq(IdentityArc<Term>),
  SumDocFreq(IdentityArc<str>),
  DocCount(IdentityArc<str>),
}

impl ReaderFunction {
  fn apply<R: IndexReader>(&self, reader: &R) -> Result<f64> {
    Ok(match self {
      Self::DocFreq(term) => f64::from(reader.doc_freq(&term.object)?),
      Self::MaxDoc => f64::from(reader.max_doc()?),
      Self::NumDocs => f64::from(reader.num_docs()?),
      Self::NumDeletedDocs => f64::from(reader.num_deleted_docs()?),
      Self::TotalTermFreq(term) => reader.total_term_freq(&term.object)? as f64,
      Self::SumDocFreq(field) => reader.get_sum_doc_freq(&field.object)? as f64,
      Self::DocCount(field) => f64::from(reader.get_doc_count(&field.object)?),
    })
  }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct IndexReaderDoubleValuesSource {
  func: ReaderFunction,
  description: Arc<str>,
}

impl IndexReaderDoubleValuesSource {
  fn new<D: Into<Arc<str>>>(func: ReaderFunction, description: D) -> Self {
    Self {
      func,
      description: description.into(),
    }
  }
}

impl DoubleValuesSource for IndexReaderDoubleValuesSource {
  type Values<LR: LeafReader> = ConstantDoubleValues;

  fn get_values<LR: LeafReader>(
    &self,
    _ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    Err(LuceneError::unsupported_operation(
      "IndexReaderFunction must be rewritten before use",
    ))
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = NoCacheConstantDoubleValuesSource;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self::Rewritten> {
    let value = self.func.apply(searcher.get_index_reader())?;
    Ok(NoCacheConstantDoubleValuesSource {
      value,
      parent: self.clone(),
    })
  }
}

impl Display for IndexReaderDoubleValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.description)
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for IndexReaderDoubleValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}

#[derive(Clone, Debug)]
pub struct NoCacheConstantDoubleValuesSource {
  value: f64,
  parent: IndexReaderDoubleValuesSource,
}

impl DoubleValuesSource for NoCacheConstantDoubleValuesSource {
  type Values<LR: LeafReader> = ConstantDoubleValues;

  fn get_values<LR: LeafReader>(
    &self,
    _ctx: &LeafReaderContext<LR>,
    _scores: Option<&mut dyn DoubleValues>,
  ) -> Result<Self::Values<LR>> {
    Ok(ConstantDoubleValues { value: self.value })
  }

  fn needs_scores(&self) -> bool {
    false
  }

  type Rewritten = Self;

  fn rewrite<IRC: IndexReaderContext, SIM: Similarity>(
    &self,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Self> {
    Ok(self.clone())
  }
}

impl PartialEq for NoCacheConstantDoubleValuesSource {
  fn eq(&self, other: &Self) -> bool {
    CoreHelper::compare_f64(other.value, self.value).is_eq() && self.parent == other.parent
  }
}

impl Eq for NoCacheConstantDoubleValuesSource {}

impl Hash for NoCacheConstantDoubleValuesSource {
  fn hash<H: Hasher>(&self, state: &mut H) {
    BitUtil::double_to_long_bits(self.value).hash(state);
    self.parent.hash(state);
  }
}

impl Display for NoCacheConstantDoubleValuesSource {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    Display::fmt(&self.parent, f)
  }
}

impl<IRC: IndexReaderContext> SegmentCacheable<IRC> for NoCacheConstantDoubleValuesSource {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(false)
  }
}
