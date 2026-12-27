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
use super::term_intervals_source::TermIntervalsSource;
use super::*;
use crate::core::search::disjunction_matches_iterator::DisjunctionMatchesIterator;
use crate::core::search::dummy::dummy_matches_iterator::DummyMatchesIterator;

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct MultiTermIntervalsSource {
  automaton: Arc<CompiledAutomaton>,
  max_expansions: usize,
  pattern: String,
}

impl MultiTermIntervalsSource {
  pub(super) fn new<T: Into<String>>(
    automaton: CompiledAutomaton,
    max_expansions: usize,
    pattern: T,
  ) -> Result<Self> {
    if max_expansions > get_max_clause_count() {
      return Err(LuceneError::illegal_argument(format!(
        "maxExpansions [{max_expansions}] cannot be greater than BooleanQuery.getMaxClauseCount [{}]",
        get_max_clause_count()
      )));
    }
    Ok(Self {
      automaton: Arc::new(automaton),
      max_expansions,
      pattern: pattern.into(),
    })
  }
}

impl IntervalsSource for MultiTermIntervalsSource {
  type Iter<LR: LeafReader> = DisjunctionIntervalIterator<LRPosting<LR>>;
  type Matches<LR: LeafReader> = MultiTermMatchesIterator<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    let Some(terms) = ctx.reader().terms(field)? else {
      return Ok(None);
    };
    let mut sub_sources = Vec::new();
    let mut te = self.automaton.get_terms_enum(terms)?;
    while let Some(term) = te.next()? {
      let term = term.into_owned();
      sub_sources.push(IntervalIteratorEnum::Term(
        TermIntervalsSource::intervals_from_terms_enum(term, &mut te)?,
      ));
      if sub_sources.len() > self.max_expansions {
        return Err(LuceneError::illegal_state(format!(
          "Automaton [{}] expanded to too many terms (limit {})",
          self.pattern, self.max_expansions
        )));
      }
    }
    if sub_sources.is_empty() {
      return Ok(None);
    }
    Ok(Some(DisjunctionIntervalIterator::new(sub_sources)?))
  }

  fn matches<LR: LeafReader>(
    &self,
    field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    let Some(terms) = ctx.reader().terms(field)? else {
      return Ok(None);
    };
    let mut sub_matches = Vec::new();
    let mut te = self.automaton.get_terms_enum(terms)?;
    while let Some(term) = te.next()? {
      // Java compares the count before incrementing it in this method.
      let overflow_term = if sub_matches.len() > self.max_expansions {
        Some(term.into_owned())
      } else {
        drop(term);
        None
      };
      if let Some(mi) = TermIntervalsSource::matches_from_terms_enum(&mut te, doc, field)? {
        sub_matches.push(mi);
        if let Some(term) = overflow_term {
          // Java's BytesRef uses unpadded hexadecimal bytes in this error.
          let term = term
            .as_byte_slice()
            .iter()
            .map(|byte| format!("{byte:x}"))
            .collect::<Vec<_>>()
            .join(" ");
          return Err(LuceneError::illegal_state(format!(
            "Automaton [{term}] expanded to too many terms (limit {})",
            self.max_expansions
          )));
        }
      }
    }
    // MatchesUtils.disjunction keeps one matching term directly.
    let matches = match sub_matches.len() {
      0 => return Ok(None),
      1 => MultiTermMatchesIterator::Single(sub_matches.remove(0)),
      _ => MultiTermMatchesIterator::Disjunction(DisjunctionMatchesIterator::new(sub_matches)?),
    };
    Ok(Some(matches))
  }

  fn visit<QV: QueryVisitor>(&self, field: &str, visitor: &mut QV) -> Result<()> {
    self.automaton.visit(
      visitor,
      (&IntervalQuery::new(field, self.clone())?).into(),
      field,
    )
  }

  fn min_extent(&self) -> i32 {
    1
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::MultiTerm(self.clone())])
  }
}

impl MultiTermIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    Ok(format!("MultiTerm({})", self.pattern))
  }
}

pub enum MultiTermMatchesIterator<P> {
  Single(TermIntervalMatchesIterator<P>),
  Disjunction(DisjunctionMatchesIterator<TermIntervalMatchesIterator<P>>),
}

macro_rules! dispatch_multi_term_matches {
  ($value:expr, $it:ident => $call:expr) => {
    match $value {
      Self::Single($it) => $call,
      Self::Disjunction($it) => $call,
    }
  };
}

impl<P: PostingsEnum> IntervalMatchesIterator for MultiTermMatchesIterator<P> {
  fn gaps(&self) -> Result<i32> {
    Ok(0)
  }

  fn width(&self) -> Result<i32> {
    Ok(1)
  }
}

impl<P: PostingsEnum> MatchesIterator for MultiTermMatchesIterator<P> {
  type SubMatches<'a>
    = DummyMatchesIterator
  where
    Self: 'a;

  fn next(&mut self) -> Result<bool> {
    dispatch_multi_term_matches!(self, it => it.next())
  }

  fn start_position(&self) -> Result<i32> {
    dispatch_multi_term_matches!(self, it => it.start_position())
  }

  fn end_position(&self) -> Result<i32> {
    dispatch_multi_term_matches!(self, it => it.end_position())
  }

  fn start_offset(&self) -> Result<i32> {
    dispatch_multi_term_matches!(self, it => it.start_offset())
  }

  fn end_offset(&self) -> Result<i32> {
    dispatch_multi_term_matches!(self, it => it.end_offset())
  }

  fn get_sub_matches(&mut self) -> Result<Option<Self::SubMatches<'_>>> {
    dispatch_multi_term_matches!(self, it => it.get_sub_matches())
  }

  fn get_query(&self) -> Result<&Arc<Query>> {
    dispatch_multi_term_matches!(self, it => it.get_query())
  }
}
