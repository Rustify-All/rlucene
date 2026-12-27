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

/// A source returning no matches.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct NoMatchIntervalsSource {
  reason: String,
}

impl NoMatchIntervalsSource {
  pub(super) fn new<T: Into<String>>(reason: T) -> Self {
    Self {
      reason: reason.into(),
    }
  }
}

impl IntervalsSource for NoMatchIntervalsSource {
  type Iter<LR: LeafReader> = IntervalIteratorEnum<LRPosting<LR>>;
  type Matches<LR: LeafReader> = IntervalMatchesIteratorEnum<LRPosting<LR>>;

  fn intervals<LR: LeafReader>(
    &self,
    _field: &str,
    _ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    Ok(None)
  }

  fn matches<LR: LeafReader>(
    &self,
    _field: &str,
    _ctx: &LeafReaderContext<LR>,
    _doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    Ok(None)
  }

  fn visit<QV: QueryVisitor>(&self, _field: &str, _visitor: &mut QV) -> Result<()> {
    Ok(())
  }

  fn min_extent(&self) -> i32 {
    0
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    Ok(vec![IntervalsSourceEnum::NoMatches(self.clone())])
  }
}

impl NoMatchIntervalsSource {
  pub(super) fn description(&self) -> Result<String> {
    Ok(format!("NOMATCH({})", self.reason))
  }
}
