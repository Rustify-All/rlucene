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
use crate::core::search::collector::Collector;
use crate::core::search::collector_manager::CollectorManager;
use crate::core::search::explanation::Explanation;
use crate::core::search::field_comparator::FieldComparatorValue;
use crate::core::search::field_value_hit_queue::TopFieldScoreDoc;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::query::QueryWeight;
use crate::core::search::rescorer::Rescorer;
use crate::core::search::score::Score;
use crate::core::search::score_doc::{ScoreDoc, ScoreDocLike};
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort::Sort;
use crate::core::search::top_docs::{TopDocs, TopDocsLike};
use crate::core::search::top_docs_collector::TopDocsCollector;
use crate::core::search::top_field_collector_manager::TopFieldCollectorManager;
use crate::core::search::top_field_docs::TopFieldDocs;
use crate::core::search::total_hits::{Relation, TotalHits};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::number::format_java_float;
use std::sync::Arc;

/// A [`Rescorer`] that re-sorts according to a provided [`Sort`].
pub struct SortRescorer {
  sort: Arc<Sort>,
}
impl SortRescorer {
  /// Stores the sort criteria used to reorder the first-pass hits.
  pub fn new<S: Into<Arc<Sort>>>(sort: S) -> Self {
    Self { sort: sort.into() }
  }
}
impl Rescorer for SortRescorer {
  type TopDocs = TopFieldDocs;

  fn rescore<IRC, SIM, TD>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    first_pass_top_docs: &TD,
    top_n: usize,
  ) -> Result<Self::TopDocs>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    TD: TopDocsLike,
    IndexSearcher<IRC, SIM>: Sync,
  {
    // Copy references to the hits and sort by ascending document ID.
    let mut hits: Vec<_> = first_pass_top_docs.score_docs().iter().collect();
    hits.sort_by_key(|hit| hit.doc());

    let leaves = searcher.get_leaf_contexts()?;

    let mut collector = TopFieldCollectorManager::new(self.sort.clone(), top_n, i32::MAX as usize)?
      .new_collector()?;

    // Merge the sorted document IDs with the reader's leaves.
    let mut hit_upto = 0;
    let mut reader_upto = -1;
    let mut end_doc = 0;
    let mut doc_base = 0;

    let mut leaf_collector = None;
    let mut score = Score::default();

    while hit_upto < hits.len() {
      let hit = hits[hit_upto];
      let doc_id = hit.doc();
      let mut reader_context = None;
      while doc_id >= end_doc {
        reader_upto += 1;
        let context = leaves.get(reader_upto as usize).ok_or_else(|| {
          LuceneError::array_index_out_of_bounds(format!("leaf index {reader_upto}"))
        })?;
        reader_context = Some(context);
        end_doc = context.doc_base as i32 + context.reader().max_doc()?;
      }

      if let Some(reader_context) = reader_context {
        // We advanced to another segment. Release the previous collector's borrow.
        leaf_collector.take();
        let mut next =
          collector.get_leaf_collector(reader_context, None::<&QueryWeight<IRC, SIM>>, searcher)?;
        next.set_scorer(&mut score)?;
        leaf_collector = Some(next);
        doc_base = reader_context.doc_base as i32;
      }

      score.score = hit.score();
      leaf_collector
        .as_mut()
        .ok_or_else(|| LuceneError::illegal_argument("first-pass docID must be non-negative"))?
        .collect(doc_id - doc_base, &mut score)?;

      hit_upto += 1;
    }
    drop(leaf_collector);

    let mut rescored_docs = collector.top_docs()?;
    // Restore scores through references sorted by document ID, leaving the
    // result order intact. Pairing by index assumes that top_n retained every
    // first-pass hit. A truncated result may contain a different set of IDs.
    debug_assert_eq!(hits.len(), rescored_docs.score_docs().len());
    let mut rescored_docs_clone: Vec<_> = rescored_docs
      .score_docs_mut()
      .iter_mut()
      .map(TopFieldScoreDoc::score_doc_mut)
      .collect();
    rescored_docs_clone.sort_by_key(|hit| hit.doc);
    for (i, hit) in rescored_docs_clone.into_iter().enumerate() {
      hit.score = hits[i].score();
    }
    Ok(rescored_docs)
  }

  fn explain<IRC, SIM>(
    &self,
    searcher: &IndexSearcher<IRC, SIM>,
    first_pass_explanation: Explanation,
    doc_id: i32,
  ) -> Result<Explanation>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let first_score = first_pass_explanation
      .get_value()
      .to_f32()
      .ok_or_else(|| LuceneError::illegal_state("non-numeric score explanation"))?;
    let one_hit = TopDocs::new(
      TotalHits::new(1, Relation::EqualTo),
      [ScoreDoc::new(doc_id, first_score)],
    );
    let hits = self.rescore(searcher, &one_hit, 1)?;
    debug_assert_eq!(hits.total_hits().value, 1);

    let mut subs = Vec::new();

    // Add first pass.
    let first = Explanation::match_(
      first_pass_explanation.get_value().clone(),
      "first pass score",
      [first_pass_explanation],
    );
    subs.push(first);

    let fields = hits.score_docs()[0].fields()?;

    // Show each sort key as text, using "null" for missing values. These
    // details describe the order and contribute no score.
    let sort_fields = self.sort.get_sort();
    for (i, sort_field) in sort_fields.iter().enumerate() {
      let value = match &fields[i] {
        FieldComparatorValue::Missing => "null".to_owned(),
        FieldComparatorValue::Double(v) => format_java_float(*v),
        FieldComparatorValue::Float(v) => format_java_float(*v),
        FieldComparatorValue::Int(v) => v.to_string(),
        FieldComparatorValue::Long(v) => v.to_string(),
        FieldComparatorValue::TermVal(v) => v.to_string(),
      };
      subs.push(Explanation::match_no_details(
        0.0f32,
        format!("sort field {sort_field} value={value}"),
      ));
    }

    // TODO: Let the sort explain its own values so expression-based sorting
    // would not need a separate rescorer.
    Ok(Explanation::match_(
      0.0f32,
      format!("sort field values for sort={}", self.sort),
      subs,
    ))
  }
}
