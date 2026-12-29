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
use super::*;

/// Retrieves documents containing intervals returned by an [`IntervalsSource`].
///
/// Use [`Intervals`] to construct interval sources.
///
/// A document's score is a function of the sloppy frequency of its matching
/// intervals. Each interval contributes `1 / max(1, length - min_extent + 1)`,
/// where `length` includes both endpoints and [`min_extent`](IntervalsSource::min_extent)
/// is the source's minimum interval width. More matches increase the frequency,
/// and wider intervals contribute less. Two optional parameters adjust the score.
///
/// * `pivot` is the sloppy frequency at which the score is 0.5. It defaults to 1.
/// * Increasing `exp` makes the score rise more slowly below the pivot and
///   faster above it. The exponent defaults to 1.
///
/// The best values for `pivot` and `exp` depend on the queries and the document corpus.
///
/// Unboosted scores range from 0 to 1. Wrap the query in a
/// [`BoostQuery`](crate::core::search::boost_query::BoostQuery) for a higher
/// contribution.
#[derive(Debug, Clone)]
pub struct IntervalQuery {
  field: String,
  intervals_source: IntervalsSourceEnum,
  score_function: IntervalScoreFunctionEnum,
  id: Identity,
}

impl IntervalQuery {
  /// Creates a query for `field` that retrieves intervals from `intervals_source`.
  pub fn new<T: Into<String>, S: Into<IntervalsSourceEnum>>(
    field: T,
    intervals_source: S,
  ) -> Result<Self> {
    Ok(Self::with_score_function(
      field,
      intervals_source,
      IntervalScoreFunctionEnum::saturation_function(1.0)?,
    ))
  }

  /// Creates a query for `field` that retrieves intervals from `intervals_source`
  /// with a scoring pivot.
  ///
  /// `pivot` is the sloppy frequency at which the score is 0.5. It must be positive and finite.
  pub fn with_pivot<T: Into<String>, S: Into<IntervalsSourceEnum>>(
    field: T,
    intervals_source: S,
    pivot: f32,
  ) -> Result<Self> {
    Ok(Self::with_score_function(
      field,
      intervals_source,
      IntervalScoreFunctionEnum::saturation_function(pivot)?,
    ))
  }

  /// Creates a query for `field` that retrieves intervals from `intervals_source`
  /// with a scoring pivot and exponent.
  ///
  /// `pivot` is the sloppy frequency at which the score is 0.5. Increasing `exp`
  /// makes the score rise more slowly below the pivot and faster above it.
  /// Both parameters must be positive and finite.
  pub fn with_pivot_and_exponent<T: Into<String>, S: Into<IntervalsSourceEnum>>(
    field: T,
    intervals_source: S,
    pivot: f32,
    exp: f32,
  ) -> Result<Self> {
    Ok(Self::with_score_function(
      field,
      intervals_source,
      IntervalScoreFunctionEnum::sigmoid_function(pivot, exp)?,
    ))
  }
  fn with_score_function<T: Into<String>, S: Into<IntervalsSourceEnum>>(
    field: T,
    intervals_source: S,
    score_function: IntervalScoreFunctionEnum,
  ) -> Self {
    Self {
      field: field.into(),
      intervals_source: intervals_source.into(),
      score_function,
      id: Identity::new(),
    }
  }

  /// The field to query.
  pub fn get_field(&self) -> &str {
    &self.field
  }
}

impl QueryBase for IntervalQuery {
  type Weight<IRC: IndexReaderContext + 'static, SIM: Similarity> = IntervalWeight;

  fn to_string(&self, field: &str) -> Result<String> {
    let prefix = if self.get_field() != field {
      format!("{}:", self.get_field())
    } else {
      String::new()
    };
    Ok(format!("{prefix}{}", self.intervals_source.description()?))
  }

  fn create_weight<IRC: IndexReaderContext + 'static, SIM: Similarity>(
    self,
    _searcher: &IndexSearcher<IRC, SIM>,
    _score_mode: &ScoreMode,
    boost: f32,
  ) -> Result<Self::Weight<IRC, SIM>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    Ok(IntervalWeight::new(self, boost))
  }

  fn visit<QV: QueryVisitor>(&self, visitor: &mut QV) -> Result<()> {
    if visitor.accept_field(&self.field) {
      self.intervals_source.visit(&self.field, visitor)?;
    }
    Ok(())
  }
}

impl PartialEq for IntervalQuery {
  fn eq(&self, other: &Self) -> bool {
    self.field == other.field && self.intervals_source == other.intervals_source
  }
}

impl Eq for IntervalQuery {}

impl Hash for IntervalQuery {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.field.hash(state);
    self.intervals_source.hash(state)
  }
}

impl HasIdentity for IntervalQuery {
  fn identity(&self) -> &Identity {
    &self.id
  }
}

impl Accountable for IntervalQuery {
  fn ram_bytes_used(&self) -> Result<i64> {
    Ok(QUERY_DEFAULT_RAM_BYTES_USED)
  }
}

pub struct IntervalWeight {
  parent_query: IntervalQuery,
  boost: f32,
}

impl IntervalWeight {
  fn new(parent_query: IntervalQuery, boost: f32) -> Self {
    Self {
      parent_query,
      boost,
    }
  }
}

impl<IRC: IndexReaderContext + 'static, SIM: Similarity> Weight<IRC, SIM> for IntervalWeight {
  fn explain(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Explanation>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    if let Some(mut scorer) = self.scorer(context, searcher)? {
      let new_doc = scorer.advance(doc)?;
      if new_doc == doc {
        let freq = scorer.freq()?;
        return Ok(self.parent_query.score_function.explain(
          &self.parent_query.to_string("")?,
          self.boost,
          freq,
        ));
      }
    }
    Ok(Explanation::no_match_no_details("no matching intervals"))
  }

  fn matches<'a>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
    _searcher: &'a IndexSearcher<IRC, SIM>,
  ) -> Result<Option<QueryWeightMatches<'a, IRC, SIM>>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    for_field(&self.parent_query.field, (self, context, doc).into())
  }

  fn get_query(&self) -> QueryRef<'_> {
    (&self.parent_query).into()
  }

  type ScorerSupplier =
    DefaultScorerSupplier<IntervalScorer<TermsPosting<<IRCLeafReader<IRC> as LeafReader>::Terms>>>;

  fn scorer_supplier(
    &self,
    context: &LeafReaderContext<IRCLeafReader<IRC>>,
    _searcher: &IndexSearcher<IRC, SIM>,
  ) -> Result<Option<Self::ScorerSupplier>>
  where
    IndexSearcher<IRC, SIM>: Sync,
  {
    let query = &self.parent_query;
    let Some(intervals) = query.intervals_source.intervals(&query.field, context)? else {
      return Ok(None);
    };
    let scorer = IntervalScorer::new(
      intervals,
      query.intervals_source.min_extent(),
      self.boost,
      &query.score_function,
    );
    Ok(Some(DefaultScorerSupplier::new(scorer)))
  }
}

impl<IRC: IndexReaderContext + 'static> SegmentCacheable<IRC> for IntervalWeight {
  fn is_cacheable(&self, _ctx: &LeafReaderContext<IRCLeafReader<IRC>>) -> Result<bool> {
    Ok(true)
  }
}

impl IntervalWeight {
  pub(crate) fn matches_iterator<'a, IRC: IndexReaderContext + 'static, SIM: Similarity>(
    &'a self,
    context: &'a LeafReaderContext<IRCLeafReader<IRC>>,
    doc: i32,
  ) -> Result<Option<QueryWeightMatchesIterator<'a, IRCLeafReader<IRC>, SIM>>> {
    let query = &self.parent_query;

    let Some(matches) = query.intervals_source.matches(&query.field, context, doc)? else {
      return Ok(None);
    };
    let matches = IntervalWeightMatchesIterator {
      matches,
      query: Arc::new(IntervalQuery::new(&query.field, query.intervals_source.clone())?.into()),
    };
    Ok(Some(Box::new(matches).into()))
  }
}

/// The filter returned by `IntervalWeight.matches`. It supplies the outer
/// interval query while the delegate supplies match positions and submatches.
pub struct IntervalWeightMatchesIterator<P> {
  matches: IntervalMatchesIteratorEnum<P>,
  // The trait borrows the query, so retain the default-scored query on the cursor.
  query: Arc<Query>,
}

impl<P: PostingsEnum> MatchesIterator for IntervalWeightMatchesIterator<P> {
  type SubMatches<'a>
    = IntervalSubMatchesIterator<'a, P>
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    self.matches.next()
  }

  fn start_position(&self) -> Result<i32> {
    self.matches.start_position()
  }

  fn end_position(&self) -> Result<i32> {
    self.matches.end_position()
  }

  fn start_offset(&self) -> Result<i32> {
    self.matches.start_offset()
  }

  fn end_offset(&self) -> Result<i32> {
    self.matches.end_offset()
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    self.matches.get_sub_matches()
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    Ok(&self.query)
  }
}
