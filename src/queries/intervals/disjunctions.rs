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
pub(super) struct Disjunctions;

impl Disjunctions {
  // Given sources containing disjunctions and a combiner function, pull the
  // disjunctions to the top of the source tree.
  // FUNC(a, b, OR(c, "d e")) => [FUNC(a, b, c), FUNC(a, b, "d e")]
  pub(super) fn pull_up<S: IntervalsSource, T, F>(sources: &[S], function: F) -> Result<Vec<T>>
  where
    F: Fn(Vec<IntervalsSourceEnum>) -> T,
  {
    let mut rewritten = vec![Vec::new()];
    for source in sources {
      let disjuncts = Self::split_disjunctions(source)?;
      let count = disjuncts.len();
      if count != 1 && rewritten.len().saturating_mul(count) > get_max_clause_count() {
        return Err(LuceneError::illegal_argument(
          "Too many disjunctions to expand",
        ));
      }
      if count == 0 {
        rewritten = Vec::new();
        continue;
      }
      let mut to_add = Vec::new();
      // Clone the prefixes for earlier disjuncts, then reuse them for the last group.
      for (index, disjunct) in disjuncts.into_iter().enumerate() {
        let lists = if index + 1 == count {
          rewritten.as_mut_slice()
        } else {
          let start = to_add.len();
          to_add.extend_from_slice(&rewritten);
          &mut to_add[start..]
        };
        if let Some((last, preceding)) = lists.split_last_mut() {
          for list in preceding {
            list.push(disjunct.clone());
          }
          last.push(disjunct);
        }
      }
      if !to_add.is_empty() {
        to_add.append(&mut rewritten);
        rewritten = to_add;
      }
    }
    Ok(rewritten.into_iter().map(function).collect())
  }

  // Given a source containing disjunctions and a mapping function, pull the
  // disjunctions to the top of the source tree.
  pub(super) fn pull_up_source<S: IntervalsSource, T, F>(source: &S, function: F) -> Result<Vec<T>>
  where
    F: Fn(IntervalsSourceEnum) -> T,
  {
    Ok(
      Self::split_disjunctions(source)?
        .into_iter()
        .map(function)
        .collect(),
    )
  }

  // Split disjunctions into individual sources.
  // Group clauses with a minimum extent of 1 into a single source. Overlapping
  // intervals of length 1 can be treated as identical, and all combinatorial
  // sources have a minimum extent greater than 1.
  fn split_disjunctions<S: IntervalsSource>(source: &S) -> Result<Vec<IntervalsSourceEnum>> {
    let mut singletons = Vec::new();
    let mut non_singletons = Vec::new();
    for disjunct in source.pull_up_disjunctions()? {
      if disjunct.min_extent() == 1 {
        singletons.push(disjunct);
      } else {
        non_singletons.push(disjunct);
      }
    }
    let mut split = Vec::new();
    if !singletons.is_empty() {
      split.push(Intervals::or(singletons));
    }
    split.extend(non_singletons);
    Ok(split)
  }
}
