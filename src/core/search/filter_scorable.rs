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
use crate::core::search::scorable::{ChildScorable, Scorable};
use crate::core::util::error::lucene_error::{LuceneError, Result};
/// Borrows a [`Scorable`] and forwards score requests. The default
/// [`set_min_competitive_score`](Scorable::set_min_competitive_score) ignores
/// thresholds, so they do not reach the wrapped scorer. `cost` returns an
/// unsupported-operation error and `get_children` is unimplemented.
pub struct FilterScorable<'a, S>
where
  S: ?Sized,
{
  pub(crate) in_: &'a mut S,
}
impl<'a, S> FilterScorable<'a, S>
where
  S: ?Sized,
{
  /// Borrows the underlying scorer for the lifetime of this wrapper.
  pub fn new(in_: &'a mut S) -> Self {
    Self { in_ }
  }
}
impl<S> Scorable for FilterScorable<'_, S>
where
  S: Scorable + ?Sized,
{
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    self.in_.score()
  }

  fn get_children(&mut self) -> Result<Vec<ChildScorable<Self::Child<'_>>>> {
    todo!()
  }

  fn cost(&self) -> Result<i64> {
    Err(LuceneError::unsupported_operation(""))
  }

  #[cfg(test)]
  fn scorable_test_type_name(&self) -> &'static str {
    self.in_.scorable_test_type_name()
  }
}

impl<S> crate::core::search::scorable::FixedScore for FilterScorable<'_, S> where S: ?Sized {}
