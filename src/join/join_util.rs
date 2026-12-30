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
use crate::core::document::double_point::DoublePoint;
use crate::core::document::float_point::FloatPoint;
use crate::core::document::int_point::IntPoint;
use crate::core::document::long_point::LongPoint;
use crate::core::index::BytesRef;
use crate::core::index::doc_values::{DocValues, Numeric, SortedNumeric};
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::LeafReader;
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::numeric_doc_values::NumericDocValues;
use crate::core::index::ordinal_map::OrdinalMap;
use crate::core::index::sorted_doc_values::SortedDocValues;
use crate::core::index::sorted_numeric_doc_values::SortedNumericDocValues;
use crate::core::search::collector::Collector;
use crate::core::search::doc_id_set_iterator::EmptyDISI;
use crate::core::search::index_searcher::IndexSearcher;
use crate::core::search::leaf_collector::LeafCollector;
use crate::core::search::match_no_docs_query::MatchNoDocsQuery;
use crate::core::search::point_in_set_query::PointInSetQuery;
use crate::core::search::query::{IntoQuery, Query};
use crate::core::search::scorable::Scorable;
use crate::core::search::score_mode::ScoreMode as CollectorScoreMode;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::sort_field::SortFieldType;
use crate::core::search::weight::Weight;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::core_helper::CoreHelper;
use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::long_values::Identity;
use crate::join::ScoreMode;
use crate::join::doc_values_terms_collector::DocValuesTermsCollector;
use crate::join::generic_terms_collector::{
  CollectorVisitor, GenericTermsCollector, create_collector_mv, create_collector_sv,
};
use crate::join::global_ordinals_collector::GlobalOrdinalsCollector;
use crate::join::global_ordinals_query::GlobalOrdinalsQuery;
use crate::join::global_ordinals_with_score_collector::{Avg, Max, Min, NoScore, Sum};
use crate::join::global_ordinals_with_score_query::GlobalOrdinalsWithScoreQuery;
use crate::join::point_in_set_including_score_query::{
  NumericPointInSetQuery, PointInSetIncludingScoreQuery, ScoredPoint, Stream,
};
use crate::join::terms_including_score_query::TermsIncludingScoreQuery;
use crate::join::terms_query::{JoinTerms, TermsQuery};
use std::collections::{HashMap, HashSet};
use std::fmt::{self, Display};
use std::sync::Arc;

/// Utility for query time joining.
pub struct JoinUtil;

impl JoinUtil {
  /// Joins the terms in `from_field` from documents matching `from_query` to `to_field`.
  /// Execute the returned query with an [`IndexSearcher`] to retrieve documents with matching terms.
  ///
  /// Set `multiple_values_per_document` when the source field can have several values per
  /// document. In this mode the first matching term in sorted order supplies the target
  /// document's score, even if a later term scores higher. [`ScoreMode::None`] skips scoring.
  ///
  /// All unique join values are kept in memory. Scoring requires an additional float per unique
  /// join value, and [`ScoreMode::Avg`] also requires an integer per unique join value.
  pub fn create_join_query<Q, IRC, SIM>(
    from_field: &str,
    multiple_values_per_document: bool,
    to_field: &str,
    from_query: Q,
    from_searcher: &IndexSearcher<IRC, SIM>,
    score_mode: ScoreMode,
  ) -> Result<Query>
  where
    Q: IntoQuery,
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let join = CreateJoinQuery {
      multiple_values_per_document,
      to_field,
      from_query: from_query.into_query(),
      from_field,
      from_searcher,
      score_mode,
    };
    if multiple_values_per_document {
      let mv_function = DocValuesTermsCollector::sorted_set_doc_values(from_field);
      create_collector_mv(mv_function, score_mode, join)
    } else {
      let sv_function = DocValuesTermsCollector::sorted_doc_values(from_field);
      create_collector_sv(sv_function, score_mode, join)
    }
  }

  /// Joins single- or multi-valued numeric fields at query time.
  ///
  /// The same considerations as for [`Self::create_join_query`] apply, although
  /// memory consumption may be higher. The source uses numeric or sorted numeric
  /// doc values. The type must match the destination [`IntPoint`], [`LongPoint`],
  /// [`FloatPoint`] or [`DoublePoint`] field.
  pub fn create_join_query_numeric<Q, IRC, SIM>(
    from_field: &str,
    multiple_values_per_document: bool,
    to_field: &str,
    numeric_type: SortFieldType,
    from_query: Q,
    from_searcher: &IndexSearcher<IRC, SIM>,
    score_mode: ScoreMode,
  ) -> Result<Query>
  where
    Q: IntoQuery,
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let join_values = HashSet::new();
    let scores = NumericScores {
      aggregated_scores: HashMap::new(),
      occurrences: HashMap::new(),
    };
    let join = CreateJoinQuery {
      multiple_values_per_document,
      to_field,
      from_query: from_query.into_query(),
      from_field,
      from_searcher,
      score_mode,
    };

    // Bind both operations before constructing the collector. The maps are
    // borrowed mutably during search and immutably when encoding the points.
    match score_mode {
      ScoreMode::Max => join.create_numeric_query::<true, _, _>(
        numeric_type,
        join_values,
        scores,
        NumericScores::max,
        NumericScores::get,
      ),
      ScoreMode::Min => join.create_numeric_query::<true, _, _>(
        numeric_type,
        join_values,
        scores,
        NumericScores::min,
        NumericScores::get,
      ),
      ScoreMode::Total => join.create_numeric_query::<true, _, _>(
        numeric_type,
        join_values,
        scores,
        NumericScores::add_to,
        NumericScores::get,
      ),
      ScoreMode::Avg => join.create_numeric_query::<true, _, _>(
        numeric_type,
        join_values,
        scores,
        NumericScores::add_and_count,
        NumericScores::average,
      ),
      ScoreMode::None => join.create_numeric_query::<false, _, _>(
        numeric_type,
        join_values,
        scores,
        |_, _, _| Err(LuceneError::unsupported_operation("")),
        NumericScores::get,
      ),
    }
  }

  fn create_join_query_with_collector<IRC, SIM, C>(
    multiple_values_per_document: bool,
    to_field: &str,
    from_query: Query,
    from_field: &str,
    from_searcher: &IndexSearcher<IRC, SIM>,
    score_mode: ScoreMode,
    mut collector: C,
  ) -> Result<Query>
  where
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
    C: GenericTermsCollector,
  {
    from_searcher.search_with_collector(from_query.clone(), &mut collector)?;
    match score_mode {
      ScoreMode::None => {
        let (hash, pool, _) = collector.get_collected_terms();
        let id = from_searcher.get_top_reader_context().base().id().clone();
        Ok(
          TermsQuery::new(
            to_field.to_owned(),
            Arc::new(JoinTerms::new(hash, pool)?),
            from_field.to_owned(),
            Box::new(from_query),
            id,
          )?
          .into_query(),
        )
      },
      ScoreMode::Total | ScoreMode::Max | ScoreMode::Min | ScoreMode::Avg => {
        let (hash, pool, scores) = collector.get_collected_terms();
        let scores = C::get_scores_per_term(scores)?;
        let id = from_searcher.get_top_reader_context().base().id().clone();
        Ok(
          TermsIncludingScoreQuery::new(
            score_mode,
            to_field.to_owned(),
            multiple_values_per_document,
            Arc::new(JoinTerms::new(hash, pool)?),
            scores,
            from_field.to_owned(),
            Box::new(from_query),
            id,
          )?
          .into_query(),
        )
      },
    }
  }

  /// Joins on global ordinals, without filtering the number of matching source documents.
  /// Execute the join against the same top-level reader used to collect the ordinals.
  pub fn create_join_query_global_ordinals<F, T, IRC, SIM>(
    join_field: &str,
    from_query: F,
    to_query: T,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: ScoreMode,
    ordinal_map: Option<Arc<OrdinalMap>>,
  ) -> Result<Query>
  where
    F: IntoQuery,
    T: IntoQuery,
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    Self::create_join_query_global_ordinals_with_min_max(
      join_field,
      from_query,
      to_query,
      searcher,
      score_mode,
      ordinal_map,
      0,
      i32::MAX,
    )
  }

  /// A query time join using global ordinals over a dedicated join field.
  ///
  /// Each document can refer to one other document, but many documents can refer
  /// to it. The queries must distinguish the two sides. Both sides must use the
  /// same single-valued sorted doc values field with UTF-8 join values. Provide
  /// the field's ordinal map when the index contains more than one segment.
  /// The collected ordinals are specific to the top-level reader. Use the same
  /// reader to execute the join query.
  ///
  /// The inclusive bounds count matching source documents per join value. Use
  /// zero and `i32::MAX` to disable filtering. Filtering and averaging scores
  /// both require keeping occurrence counts, increasing time and memory costs.
  #[allow(clippy::too_many_arguments)]
  pub fn create_join_query_global_ordinals_with_min_max<F, T, IRC, SIM>(
    join_field: &str,
    from_query: F,
    to_query: T,
    searcher: &IndexSearcher<IRC, SIM>,
    score_mode: ScoreMode,
    mut ordinal_map: Option<Arc<OrdinalMap>>,
    min: i32,
    max: i32,
  ) -> Result<Query>
  where
    F: IntoQuery,
    T: IntoQuery,
    IRC: IndexReaderContext + 'static,
    SIM: Similarity,
    IndexSearcher<IRC, SIM>: Sync,
  {
    let num_segments = searcher.get_leaf_contexts()?.len();
    let value_count = if num_segments == 0 {
      return Ok(
        MatchNoDocsQuery::with_reason("JoinUtil.createJoinQuery with no segments").into_query(),
      );
    } else if num_segments == 1 {
      // No need to use the ordinal map, because there is just one segment.
      ordinal_map = None;
      let leaf_reader = searcher.get_leaf_contexts()?[0].reader();
      let join_sorted_doc_values = leaf_reader.get_sorted_doc_values(join_field)?;
      if let Some(values) = join_sorted_doc_values {
        i64::from(values.get_value_count()?)
      } else {
        return Ok(
          MatchNoDocsQuery::with_reason("JoinUtil.createJoinQuery: no join values").into_query(),
        );
      }
    } else {
      let Some(map) = &ordinal_map else {
        return Err(LuceneError::illegal_argument(
          "OrdinalMap is required, because there is more than 1 segment",
        ));
      };
      map.get_value_count()
    };

    let rewritten_from_query = searcher.rewrite(from_query)?;
    let rewritten_to_query = searcher.rewrite(to_query)?;
    // Bind the mapping type before passing the concrete collector to the searcher.
    macro_rules! collect {
      ($name:ident) => {
        collect!(|map| {
          let mut collector = $name::new(join_field, map, value_count, min, max)?;
          searcher.search_with_collector(rewritten_from_query.clone(), &mut collector)?;
          collector.base.into_collected_ords()
        })
      };
      (|$map:ident| $body:block) => {
        if let Some($map) = ordinal_map.as_deref() {
          $body
        } else {
          let $map = Identity;
          $body
        }
      };
    }

    let collector = match score_mode {
      ScoreMode::Total => collect!(Sum),
      ScoreMode::Min => collect!(Min),
      ScoreMode::Max => collect!(Max),
      ScoreMode::Avg => collect!(Avg),
      ScoreMode::None => {
        if min <= 1 && max == i32::MAX {
          let found_ords = collect!(|map| {
            let mut collector = GlobalOrdinalsCollector::new(join_field, map, value_count)?;
            searcher.search_with_collector(rewritten_from_query.clone(), &mut collector)?;
            collector.get_collector_ordinals()
          });
          return Ok(
            GlobalOrdinalsQuery::new(
              Arc::new(found_ords),
              join_field,
              ordinal_map,
              rewritten_to_query,
              rewritten_from_query,
              searcher.get_top_reader_context().base().id().clone(),
            )?
            .into_query(),
          );
        } else {
          collect!(NoScore)
        }
      },
    };
    Ok(
      GlobalOrdinalsWithScoreQuery::new(
        Arc::new(collector),
        score_mode,
        join_field,
        ordinal_map,
        rewritten_to_query,
        rewritten_from_query,
        min,
        max,
        searcher.get_top_reader_context().base().id().clone(),
      )?
      .into_query(),
    )
  }
}

struct CreateJoinQuery<'a, IRC: 'static, SIM: Similarity> {
  multiple_values_per_document: bool,
  to_field: &'a str,
  from_query: Query,
  from_field: &'a str,
  from_searcher: &'a IndexSearcher<IRC, SIM>,
  score_mode: ScoreMode,
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> CollectorVisitor
  for CreateJoinQuery<'_, IRC, SIM>
where
  IndexSearcher<IRC, SIM>: Sync,
{
  type Output = Query;

  fn visit<C: GenericTermsCollector>(self, collector: C) -> Result<Query> {
    JoinUtil::create_join_query_with_collector(
      self.multiple_values_per_document,
      self.to_field,
      self.from_query,
      self.from_field,
      self.from_searcher,
      self.score_mode,
      collector,
    )
  }
}

struct NumericScores {
  aggregated_scores: HashMap<i64, f32>,
  occurrences: HashMap<i64, i32>,
}

impl NumericScores {
  fn max(&mut self, key: i64, score: f32) -> Result<()> {
    self
      .aggregated_scores
      .entry(key)
      .and_modify(|current| *current = CoreHelper::max_f32(*current, score))
      .or_insert(score);
    Ok(())
  }

  fn min(&mut self, key: i64, score: f32) -> Result<()> {
    self
      .aggregated_scores
      .entry(key)
      .and_modify(|current| *current = CoreHelper::min_f32(*current, score))
      .or_insert(score);
    Ok(())
  }

  fn add_to(&mut self, key: i64, score: f32) -> Result<()> {
    self
      .aggregated_scores
      .entry(key)
      .and_modify(|sum| *sum += score)
      .or_insert(score);
    Ok(())
  }

  fn add_and_count(&mut self, key: i64, score: f32) -> Result<()> {
    self.add_to(key, score)?;
    let count = self.occurrences.entry(key).or_default();
    *count = count.wrapping_add(1);
    Ok(())
  }

  fn average(&self, join_value: i64) -> f32 {
    let aggregated_score = self.aggregated_scores[&join_value];
    let occurrence = self.occurrences[&join_value];
    aggregated_score / occurrence as f32
  }

  fn get(&self, join_value: i64) -> f32 {
    self.aggregated_scores[&join_value]
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> CreateJoinQuery<'_, IRC, SIM>
where
  IndexSearcher<IRC, SIM>: Sync,
{
  fn create_numeric_query<const NEEDS_SCORE: bool, A, S>(
    self,
    numeric_type: SortFieldType,
    mut join_values: HashSet<i64>,
    mut scores: NumericScores,
    score_aggregator: A,
    join_scorer: S,
  ) -> Result<Query>
  where
    A: Fn(&mut NumericScores, i64, f32) -> Result<()>,
    S: Fn(&NumericScores, i64) -> f32,
  {
    let aggregate = |key, score| score_aggregator(&mut scores, key, score);
    if self.multiple_values_per_document {
      let mut collector = NumericCollector::<_, true, NEEDS_SCORE> {
        from_field: self.from_field,
        join_values: &mut join_values,
        score_aggregator: aggregate,
      };
      self
        .from_searcher
        .search_with_collector(self.from_query.clone(), &mut collector)?;
    } else {
      let mut collector = NumericCollector::<_, false, NEEDS_SCORE> {
        from_field: self.from_field,
        join_values: &mut join_values,
        score_aggregator: aggregate,
      };
      self
        .from_searcher
        .search_with_collector(self.from_query.clone(), &mut collector)?;
    }

    let mut join_values_list: Vec<_> = join_values.into_iter().collect();
    join_values_list.sort_unstable();
    let points = NumericPoints {
      iterator: join_values_list.into_iter(),
      score_mode: self.score_mode,
      original_query: self.from_query,
      multiple_values_per_document: self.multiple_values_per_document,
      field: self.to_field,
      numeric_type,
    };
    points.into_query(&scores, join_scorer)
  }
}

struct NumericCollector<'a, A, const MULTI: bool, const NEEDS_SCORE: bool> {
  from_field: &'a str,
  join_values: &'a mut HashSet<i64>,
  score_aggregator: A,
}

struct MultiValueLeafCollector<'a, D, A, const NEEDS_SCORE: bool> {
  sorted_numeric_doc_values: D,
  join_values: &'a mut HashSet<i64>,
  score_aggregator: &'a mut A,
}

impl<D, A, const NEEDS_SCORE: bool> Display for MultiValueLeafCollector<'_, D, A, NEEDS_SCORE> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}

impl<D: SortedNumericDocValues, A, const NEEDS_SCORE: bool> LeafCollector
  for MultiValueLeafCollector<'_, D, A, NEEDS_SCORE>
where
  A: FnMut(i64, f32) -> Result<()>,
{
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    if self.sorted_numeric_doc_values.advance_exact(doc)? {
      let count = self.sorted_numeric_doc_values.doc_value_count()?;
      for _ in 0..count {
        let value = self.sorted_numeric_doc_values.next_value()?;
        self.join_values.insert(value);
        if NEEDS_SCORE {
          (self.score_aggregator)(value, scorer.score()?)?;
        }
      }
    }
    Ok(())
  }
}

impl<A, const NEEDS_SCORE: bool> Collector for NumericCollector<'_, A, true, NEEDS_SCORE>
where
  A: FnMut(i64, f32) -> Result<()>,
{
  type LeafCollector<'a, IRC>
    = MultiValueLeafCollector<'a, SortedNumeric<IRCLeafReader<IRC>>, A, NEEDS_SCORE>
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
    Ok(MultiValueLeafCollector {
      sorted_numeric_doc_values: DocValues::get_sorted_numeric(context.reader(), self.from_field)?,
      join_values: self.join_values,
      score_aggregator: &mut self.score_aggregator,
    })
  }

  fn score_mode(&self) -> CollectorScoreMode {
    if NEEDS_SCORE {
      CollectorScoreMode::Complete
    } else {
      CollectorScoreMode::CompleteNoScores
    }
  }
}

struct SingleValueLeafCollector<'a, D, A, const NEEDS_SCORE: bool> {
  numeric_doc_values: D,
  last_doc_id: i32,
  join_values: &'a mut HashSet<i64>,
  score_aggregator: &'a mut A,
}

impl<D, A, const NEEDS_SCORE: bool> Display for SingleValueLeafCollector<'_, D, A, NEEDS_SCORE> {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(std::any::type_name::<Self>())
  }
}

impl<D, A, const NEEDS_SCORE: bool> SingleValueLeafCollector<'_, D, A, NEEDS_SCORE> {
  fn docs_in_order(&mut self, doc_id: i32) -> bool {
    assert!(
      doc_id >= self.last_doc_id,
      "docs out of order: lastDocID={} vs docID={}",
      self.last_doc_id,
      doc_id
    );
    self.last_doc_id = doc_id;
    true
  }
}

impl<D: NumericDocValues, A, const NEEDS_SCORE: bool> LeafCollector
  for SingleValueLeafCollector<'_, D, A, NEEDS_SCORE>
where
  A: FnMut(i64, f32) -> Result<()>,
{
  type CompetitiveIterator<'a>
    = EmptyDISI
  where
    Self: 'a;

  fn collect<SC: Scorable + ?Sized>(&mut self, doc: i32, scorer: &mut SC) -> Result<()> {
    debug_assert!(self.docs_in_order(doc));
    let mut value = 0;
    if self.numeric_doc_values.advance_exact(doc)? {
      value = self.numeric_doc_values.long_value()?;
    }
    self.join_values.insert(value);
    if NEEDS_SCORE {
      (self.score_aggregator)(value, scorer.score()?)?;
    }
    Ok(())
  }
}

impl<A, const NEEDS_SCORE: bool> Collector for NumericCollector<'_, A, false, NEEDS_SCORE>
where
  A: FnMut(i64, f32) -> Result<()>,
{
  type LeafCollector<'a, IRC>
    = SingleValueLeafCollector<'a, Numeric<IRCLeafReader<IRC>>, A, NEEDS_SCORE>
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
    Ok(SingleValueLeafCollector {
      numeric_doc_values: DocValues::get_numeric(context.reader(), self.from_field)?,
      last_doc_id: -1,
      join_values: self.join_values,
      score_aggregator: &mut self.score_aggregator,
    })
  }

  fn score_mode(&self) -> CollectorScoreMode {
    if NEEDS_SCORE {
      CollectorScoreMode::Complete
    } else {
      CollectorScoreMode::CompleteNoScores
    }
  }
}

struct NumericPoints<'a> {
  iterator: std::vec::IntoIter<i64>,
  score_mode: ScoreMode,
  original_query: Query,
  multiple_values_per_document: bool,
  field: &'a str,
  numeric_type: SortFieldType,
}

impl NumericPoints<'_> {
  fn into_query<S: Fn(&NumericScores, i64) -> f32>(
    self,
    scores: &NumericScores,
    join_scorer: S,
  ) -> Result<Query> {
    let join_scorer = |value| join_scorer(scores, value);
    // Select one encoder before consuming the sorted values, reusing a single BytesRef.
    match self.numeric_type {
      SortFieldType::Int => {
        self.create_point_query(join_scorer, BitUtil::INT_BYTES, |value, encoded| {
          IntPoint::encode_dimension(value as i32, encoded, 0)
        })
      },
      SortFieldType::Long => {
        self.create_point_query(join_scorer, BitUtil::LONG_BYTES, |value, encoded| {
          LongPoint::encode_dimension(value, encoded, 0)
        })
      },
      SortFieldType::Float => {
        self.create_point_query(join_scorer, BitUtil::FLOAT_BYTES, |value, encoded| {
          FloatPoint::encode_dimension(f32::from_bits(value as u32), encoded, 0)
        })
      },
      SortFieldType::Double => {
        self.create_point_query(join_scorer, BitUtil::DOUBLE_BYTES, |value, encoded| {
          DoublePoint::encode_dimension(f64::from_bits(value as u64), encoded, 0)
        })
      },
      _ => Err(LuceneError::illegal_argument(
        "unsupported numeric type, only Integer, Long, Float and Double are supported",
      )),
    }
  }

  fn create_point_query<S: Fn(i64) -> f32, E: Fn(i64, &mut [u8])>(
    self,
    join_scorer: S,
    bytes_per_dim: usize,
    encode: E,
  ) -> Result<Query> {
    let stream = NumericStream {
      iterator: self.iterator,
      encoded: BytesRef::from_bytes(vec![0; bytes_per_dim]),
      encode,
      join_scorer,
    };
    if self.score_mode != ScoreMode::None {
      Ok(
        PointInSetIncludingScoreQuery::new(
          self.score_mode,
          self.original_query,
          self.multiple_values_per_document,
          self.field,
          bytes_per_dim,
          stream,
          self.numeric_type,
        )?
        .into_query(),
      )
    } else {
      Ok(
        PointInSetQuery::new(
          self.field,
          1,
          bytes_per_dim,
          stream,
          NumericPointInSetQuery(self.numeric_type),
        )?
        .into_query(),
      )
    }
  }
}

struct NumericStream<E, S> {
  iterator: std::vec::IntoIter<i64>,
  encoded: BytesRef<Vec<u8>>,
  encode: E,
  join_scorer: S,
}

impl<E: Fn(i64, &mut [u8]), S> NumericStream<E, S> {
  fn next_value(&mut self) -> Option<i64> {
    let value = self.iterator.next()?;
    (self.encode)(value, &mut self.encoded.bytes);
    Some(value)
  }
}

impl<E: Fn(i64, &mut [u8]), S> BytesRefIterator for NumericStream<E, S> {
  type Value<'a>
    = &'a BytesRef<Vec<u8>>
  where
    Self: 'a;

  fn next(&mut self) -> Result<Option<Self::Value<'_>>> {
    Ok(self.next_value().map(|_| &self.encoded))
  }
}

impl<E: Fn(i64, &mut [u8]), S: Fn(i64) -> f32> Stream for NumericStream<E, S> {
  fn next_with_score(&mut self) -> Result<Option<ScoredPoint<'_>>> {
    Ok(
      self
        .next_value()
        .map(|value| (&self.encoded, (self.join_scorer)(value))),
    )
  }
}
