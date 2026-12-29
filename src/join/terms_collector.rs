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
use crate::core::index::doc_values_iterator::DocValuesIterator;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::search::doc_id_set_iterator::EmptyDISI;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::weight::Weight;
use crate::core::util::ByteBlockPool;
use crate::core::util::bytes_ref_hash::DirectBytesRefHash;
use crate::core::util::error::lucene_error::Result;
use crate::join::doc_values_terms_collector::{
  DocValuesTermsCollector, Function, SortedDocValuesFunction, SortedSetFunction,
  terms_leaf_collector,
};
use crate::join::generic_terms_collector::CollectorVisitor;
use std::fmt::{self, Display};

/// Collects all terms from a specified field matching the query.
pub(super) struct TermsCollector<F> {
  base: DocValuesTermsCollector<F>,
  collector_terms: DirectBytesRefHash,
  pool: ByteBlockPool,
}

impl<F> TermsCollector<F> {
  fn new(doc_values_call: F) -> Result<Self>
  where
    F: Function,
  {
    Ok(Self {
      base: DocValuesTermsCollector::new(doc_values_call),
      collector_terms: DirectBytesRefHash::new()?,
      pool: ByteBlockPool::default(),
    })
  }

  pub(super) fn get_collector_terms(self) -> (DirectBytesRefHash, ByteBlockPool) {
    (self.collector_terms, self.pool)
  }
}

impl TermsCollector<()> {
  /// Chooses the right TermsCollector implementation.
  ///
  /// The visitor receives the concrete collector before the search starts.
  #[allow(dead_code)]
  pub(super) fn create<V: CollectorVisitor>(
    field: &str,
    multiple_values_per_document: bool,
    visitor: V,
  ) -> Result<V::Output> {
    if multiple_values_per_document {
      visitor.visit(TermsCollector::mv(
        DocValuesTermsCollector::sorted_set_doc_values(field),
      )?)
    } else {
      visitor.visit(TermsCollector::sv(
        DocValuesTermsCollector::sorted_doc_values(field),
      )?)
    }
  }
}

pub(super) struct TermsLeafCollector<'a, F: Function + 'a, LR: LeafReader> {
  doc_values: F::Values<'a, LR>,
  collector_terms: &'a mut DirectBytesRefHash,
  pool: &'a mut ByteBlockPool,
}

impl<F: Function, LR: LeafReader> Display for TermsLeafCollector<'_, F, LR> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(std::any::type_name::<TermsCollector<F>>())
  }
}

// MV works with multiple values per document.
impl<F: SortedSetFunction> TermsCollector<F> {
  pub(super) fn mv(doc_values_call: F) -> Result<Self> {
    Self::new(doc_values_call)
  }
}

impl<LR: LeafReader, F: SortedSetFunction> LeafCollector for TermsLeafCollector<'_, F, LR> {
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    let doc_values = &mut self.doc_values;
    if doc > doc_values.doc_id() {
      doc_values.advance(doc)?;
    }
    if doc == doc_values.doc_id() {
      let mut i = 0;
      while i < doc_values.doc_value_count()? {
        let ord = doc_values.next_ord()?;
        let term = doc_values.lookup_ord(ord)?;
        self.collector_terms.add(&term.as_bytes_ref(), self.pool)?;
        i += 1;
      }
    }
    Ok(())
  }
}

// SV works with a single value per document.
impl<'f> TermsCollector<SortedDocValuesFunction<'f>> {
  pub(super) fn sv(doc_values_call: SortedDocValuesFunction<'f>) -> Result<Self> {
    Self::new(doc_values_call)
  }
}

impl<LR: LeafReader> LeafCollector for TermsLeafCollector<'_, SortedDocValuesFunction<'_>, LR> {
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, _scorer: &mut SC) -> Result<()> {
    let doc_values = &mut self.doc_values;
    let value;
    let term = if doc_values.advance_exact(doc)? {
      let ord = doc_values.ord_value()?;
      value = doc_values.lookup_ord(ord)?;
      value.as_bytes_ref()
    } else {
      BytesRef::default()
    };
    self.collector_terms.add(&term, self.pool)?;
    Ok(())
  }
}

impl<F> TermsCollector<F> {
  fn score_mode(&self) -> ScoreMode {
    ScoreMode::CompleteNoScores
  }
}

impl<F: SortedSetFunction> Collector for TermsCollector<F> {
  terms_leaf_collector!(
    TermsLeafCollector<F>,
    TermsCollector::score_mode,
    collector_terms,
    pool
  );
}

impl<'f> Collector for TermsCollector<SortedDocValuesFunction<'f>> {
  terms_leaf_collector!(
    TermsLeafCollector<SortedDocValuesFunction<'f>>,
    TermsCollector::score_mode,
    collector_terms,
    pool
  );
}
