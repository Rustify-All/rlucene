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
/*
 * Code adopted from ASL-licensed Elasticsearch.
 * https://github.com/elastic/elasticsearch/blob/7.10/server/src/main/java/org/elasticsearch/index/query/IntervalBuilder.java
 *
 * Licensed to Elasticsearch under one or more contributor
 * license agreements. See the NOTICE file distributed with
 * this work for additional information regarding copyright
 * ownership. Elasticsearch licenses this file to you under
 * the Apache License, Version 2.0 (the "License"); you may
 * not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *    http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing,
 * software distributed under the License is distributed on an
 * "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY
 * KIND, either express or implied.  See the License for the
 * specific language governing permissions and limitations
 * under the License.
 */
use super::*;
use crate::core::search::index_searcher;

/// Constructs an [`IntervalsSource`] from analyzed text.
///
/// Adapted from the Apache-licensed [Elasticsearch](https://github.com/elastic/elasticsearch)
/// implementation of [IntervalBuilder](https://github.com/elastic/elasticsearch/blob/7.10/server/src/main/java/org/elasticsearch/index/query/IntervalBuilder.java).
pub struct IntervalBuilder;

const NO_INTERVALS_REASON: &str = "No terms in analyzed text";

impl IntervalBuilder {
  pub fn analyze_text<T: TokenStream<Attrs = Attributes>>(
    stream: &mut T,
    max_gaps: i32,
    ordered: bool,
  ) -> Result<IntervalsSourceEnum> {
    let attributes = stream.get_attribute_source_mut();
    let has_term = attributes.has_attribute(AttributeKey::TermToBytesRef);
    attributes.ensure_packed_token_attributes(&[
      AttributeKey::PositionIncrement,
      AttributeKey::PositionLength,
    ]);
    if !has_term {
      return Ok(Intervals::no_intervals(NO_INTERVALS_REASON).into());
    }

    // First pass. Count tokens and inspect their positions. Stacked tokens
    // indicate synonyms, and tokens spanning multiple positions form a graph.
    let mut num_tokens = 0;
    let mut has_synonyms = false;
    let mut is_graph = false;
    stream.reset()?;
    while stream.increment_token()? {
      num_tokens += 1;
      let attrs = stream.get_attribute_source();
      let position_increment = attrs.get_position_increment()?;
      if position_increment == 0 {
        has_synonyms = true;
      }
      let position_length = attrs.get_position_length()?;
      if position_length > 1 {
        is_graph = true;
      }
    }

    // Second pass. Use the token count, synonyms, and ordering and gap
    // options to build a single term, a Boolean combination, or a phrase.
    if num_tokens == 0 {
      Ok(Intervals::no_intervals(NO_INTERVALS_REASON).into())
    } else if num_tokens == 1 {
      // Single term
      Self::analyze_term(stream).map(Into::into)
    } else if is_graph {
      // Graph
      Self::combine_sources(Self::analyze_graph(stream)?, max_gaps, ordered)
    } else if has_synonyms {
      // Phrase with single-term synonyms at one or more positions.
      Self::analyze_synonyms(stream, max_gaps, ordered)
    } else {
      // Simple phrase
      Self::combine_sources(Self::analyze_terms(stream)?, max_gaps, ordered)
    }
  }

  fn analyze_term<T: TokenStream<Attrs = Attributes>>(ts: &mut T) -> Result<TermIntervalsSource> {
    ts.reset()?;
    ts.increment_token()?;
    Self::current_term(ts)
  }

  fn current_term<T: TokenStream<Attrs = Attributes>>(ts: &mut T) -> Result<TermIntervalsSource> {
    let bytes = ts
      .get_attribute_source_mut()
      .get_bytes_ref()?
      .ok_or_else(|| LuceneError::illegal_state("missing term bytes"))?;
    Ok(Intervals::term_bytes(BytesRef::deep_copy_of(bytes)?))
  }

  fn combine_sources(
    mut sources: Vec<IntervalsSourceEnum>,
    max_gaps: i32,
    ordered: bool,
  ) -> Result<IntervalsSourceEnum> {
    if sources.is_empty() {
      return Ok(Intervals::no_intervals(NO_INTERVALS_REASON).into());
    }
    if sources.len() == 1 {
      return Ok(sources.remove(0));
    }
    if max_gaps == 0 && ordered {
      return Intervals::phrase(sources);
    }
    let inner = if ordered {
      Intervals::ordered(sources)?
    } else {
      Intervals::unordered(sources)
    };
    if max_gaps == -1 {
      return Ok(inner);
    }
    Intervals::maxgaps(max_gaps, inner)
  }

  fn analyze_terms<T: TokenStream<Attrs = Attributes>>(
    ts: &mut T,
  ) -> Result<Vec<IntervalsSourceEnum>> {
    let mut terms = Vec::new();
    ts.reset()?;
    while ts.increment_token()? {
      let attrs = ts.get_attribute_source_mut();
      // Copy while the bytes borrow the attributes. Preserve the getter order
      // by checking the copy result only after reading the position.
      let term = attrs
        .get_bytes_ref()?
        .ok_or_else(|| LuceneError::illegal_state("missing term bytes"))
        .and_then(BytesRef::deep_copy_of);
      let preceding_spaces = attrs.get_position_increment()?.wrapping_sub(1);
      terms.push(Self::extend(Intervals::term_bytes(term?), preceding_spaces));
    }
    ts.end()?;
    Ok(terms)
  }

  fn extend<S: Into<IntervalsSourceEnum>>(source: S, preceding_spaces: i32) -> IntervalsSourceEnum {
    if preceding_spaces == 0 {
      return source.into();
    }
    Intervals::extend(source, preceding_spaces, 0).into()
  }

  fn analyze_synonyms<T: TokenStream<Attrs = Attributes>>(
    ts: &mut T,
    max_gaps: i32,
    ordered: bool,
  ) -> Result<IntervalsSourceEnum> {
    let mut terms = Vec::new();
    let mut synonyms = Vec::<TermIntervalsSource>::new();
    ts.reset()?;
    let mut spaces = 0;
    while ts.increment_token()? {
      let pos_inc = ts.get_attribute_source().get_position_increment()?;
      if pos_inc > 0 {
        if synonyms.len() == 1 {
          terms.push(Self::extend(synonyms.remove(0), spaces));
        } else if synonyms.len() > 1 {
          terms.push(Self::extend(Intervals::or(synonyms.drain(..)), spaces));
        }
        spaces = pos_inc.wrapping_sub(1);
      }
      synonyms.push(Self::current_term(ts)?);
    }
    if synonyms.len() == 1 {
      terms.push(Self::extend(synonyms.remove(0), spaces));
    } else {
      terms.push(Self::extend(Intervals::or(synonyms), spaces));
    }
    Self::combine_sources(terms, max_gaps, ordered)
  }

  fn analyze_graph<T: TokenStream<Attrs = Attributes>>(
    source: &mut T,
  ) -> Result<Vec<IntervalsSourceEnum>> {
    source.reset()?;
    let graph = GraphTokenStreamFiniteStrings::new(source)?;
    let mut clauses = Vec::new();
    let articulation_points = graph.articulation_points()?;
    let mut last_state = 0;
    let max_clause_count = get_max_clause_count();
    for end in articulation_points.into_iter().chain([-1]) {
      let start = last_state;
      last_state = end;
      if graph.has_side_path(start)? {
        let mut paths = Vec::new();
        for ts in graph.get_finite_strings_with_start_end(start, end)? {
          let phrase = Self::combine_sources(Self::analyze_terms(&mut ts?)?, 0, true)?;
          if paths.len() >= max_clause_count {
            return Err(index_searcher::new());
          }
          paths.push(phrase);
        }
        if !paths.is_empty() {
          clauses.push(Intervals::or(paths))
        }
      } else {
        let mut it = graph.get_finite_strings_with_start_end(start, end)?;
        let mut ts = it
          .next()
          .ok_or_else(|| LuceneError::illegal_state("expected a graph path"))??;
        clauses.extend(Self::analyze_terms(&mut ts)?);
        debug_assert!(it.next().is_none());
      }
    }
    Ok(clauses)
  }
}
