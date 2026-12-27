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

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct FixedFieldIntervalsSource<S> {
  field: String,
  source: S,
}

impl<S> FixedFieldIntervalsSource<S> {
  pub(super) fn new(field: String, source: S) -> Self {
    Self { field, source }
  }
}

impl<S> IntervalsSource for FixedFieldIntervalsSource<S>
where
  S: IntervalsSource + Clone + Into<IntervalsSourceEnum>,
{
  type Iter<LR: LeafReader> = S::Iter<LR>;
  type Matches<LR: LeafReader> = S::Matches<LR>;

  fn intervals<LR: LeafReader>(
    &self,
    _field: &str,
    ctx: &LeafReaderContext<LR>,
  ) -> Result<Option<Self::Iter<LR>>> {
    self.source.intervals(&self.field, ctx)
  }

  fn matches<LR: LeafReader>(
    &self,
    _field: &str,
    ctx: &LeafReaderContext<LR>,
    doc: i32,
  ) -> Result<Option<Self::Matches<LR>>> {
    self.source.matches(&self.field, ctx, doc)
  }

  fn visit<QV: QueryVisitor>(&self, _field: &str, visitor: &mut QV) -> Result<()> {
    self.source.visit(&self.field, visitor)
  }

  fn min_extent(&self) -> i32 {
    self.source.min_extent()
  }

  fn pull_up_disjunctions(&self) -> Result<Vec<IntervalsSourceEnum>> {
    let inner = self.source.pull_up_disjunctions()?;
    if inner.len() == 1 {
      return Ok(vec![self.clone().into()]);
    }
    let mut fixed = Vec::with_capacity(inner.len());
    for source in inner {
      let source = Intervals::fix_field(&self.field, source).into();
      if !fixed.contains(&source) {
        fixed.push(source);
      }
    }
    Ok(fixed)
  }
}

impl<S: Into<IntervalsSourceEnum>> From<FixedFieldIntervalsSource<S>> for IntervalsSourceEnum {
  fn from(fixed: FixedFieldIntervalsSource<S>) -> Self {
    Self::FixedField(Box::new(FixedFieldIntervalsSource::new(
      fixed.field,
      fixed.source.into(),
    )))
  }
}

impl FixedFieldIntervalsSource<IntervalsSourceEnum> {
  pub(super) fn description(&self) -> Result<String> {
    Ok(format!(
      "FIELD({},{})",
      self.field,
      self.source.description()?
    ))
  }
}

impl<S: std::fmt::Display> std::fmt::Display for FixedFieldIntervalsSource<S> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "FIELD({},{})", self.field, self.source)
  }
}

impl<S: std::fmt::Display> std::fmt::Debug for FixedFieldIntervalsSource<S> {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    std::fmt::Display::fmt(self, f)
  }
}
