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
use crate::core::index::doc_values::{DocValues, Sorted, SortedSet};
use crate::core::index::index_reader_context::IndexReaderContext;
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::sorted_set_doc_values::SortedSetDocValues;
use crate::core::util::error::lucene_error::Result;

pub(super) trait Function {
  type Values<'a, LR: LeafReader>
  where
    Self: 'a;
  fn apply<LR: LeafReader>(&mut self, reader: &LR) -> Result<Self::Values<'_, LR>>;
}

pub(super) struct DocValuesTermsCollector<F> {
  doc_values_call: F,
}

impl<F: Function> DocValuesTermsCollector<F> {
  pub(super) fn new(doc_values_call: F) -> Self {
    Self { doc_values_call }
  }

  pub(super) fn do_set_next_reader<LR: LeafReader>(
    &mut self,
    context: &LeafReaderContext<LR>,
  ) -> Result<F::Values<'_, LR>> {
    self.doc_values_call.apply(context.reader())
  }
}

pub(super) struct SortedDocValuesFunction<'a>(&'a str);
pub(super) struct SortedSetDocValuesFunction<'a>(&'a str);

impl DocValuesTermsCollector<()> {
  pub(super) fn sorted_doc_values(field: &str) -> SortedDocValuesFunction<'_> {
    SortedDocValuesFunction(field)
  }

  pub(super) fn sorted_set_doc_values(field: &str) -> SortedSetDocValuesFunction<'_> {
    SortedSetDocValuesFunction(field)
  }
}

impl Function for SortedDocValuesFunction<'_> {
  type Values<'a, LR: LeafReader>
    = Sorted<LR>
  where
    Self: 'a;
  fn apply<LR: LeafReader>(&mut self, reader: &LR) -> Result<Sorted<LR>> {
    DocValues::get_sorted(reader, self.0)
  }
}

pub(super) trait SortedSetFunction {
  type SortedSet<'a, LR: LeafReader>: SortedSetDocValues
  where
    Self: 'a;
  fn get_sorted_set<LR: LeafReader>(&mut self, reader: &LR) -> Result<Self::SortedSet<'_, LR>>;
}

impl SortedSetFunction for SortedSetDocValuesFunction<'_> {
  type SortedSet<'a, LR: LeafReader>
    = SortedSet<LR>
  where
    Self: 'a;
  fn get_sorted_set<LR: LeafReader>(&mut self, reader: &LR) -> Result<SortedSet<LR>> {
    DocValues::get_sorted_set(reader, self.0)
  }
}

impl<F: SortedSetFunction> Function for F {
  type Values<'a, LR: LeafReader>
    = F::SortedSet<'a, LR>
  where
    Self: 'a;
  fn apply<LR: LeafReader>(&mut self, reader: &LR) -> Result<Self::Values<'_, LR>> {
    self.get_sorted_set(reader)
  }
}

// Each Collector impl fixes the DocValues and scoring types before any documents
// are collected. The leaf owns its cursor and borrows only the cross-leaf state.
macro_rules! terms_leaf_collector {
  ($leaf:ident<$function:ty $(, $mode:ty)?>, $score_mode:path, $($field:ident),+ $(,)?) => {
    type LeafCollector<'a, IRC> = $leaf<'a, $function, IRCLeafReader<IRC> $(, $mode)?>
    where
      Self: 'a,
      IRC: IndexReaderContext + 'a;

    fn get_leaf_collector<'a, W, IRC, SIM>(
      &'a mut self,
      context: &LeafReaderContext<IRCLeafReader<IRC>>,
      _weight: Option<&W>,
      _searcher: &IndexSearcher<IRC, SIM>,
    ) -> Result<Self::LeafCollector<'a, IRC>>
    where
      SIM: Similarity,
      IRC: IndexReaderContext,
      W: Weight<IRC, SIM> + ?Sized,
      IndexSearcher<IRC, SIM>: Sync,
    {
      Ok($leaf {
        doc_values: self.base.do_set_next_reader(context)?,
        $($field: &mut self.$field,)+
      })
    }

    fn score_mode(&self) -> $crate::core::search::score_mode::ScoreMode {
      $score_mode(self)
    }
  };
}
pub(super) use terms_leaf_collector;
