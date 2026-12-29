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
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::util::error::lucene_error::Result;

/// Stores the current score and the minimum competitive score directly.
/// [`Default`] initializes both to zero.
#[derive(Default)]
pub struct SimpleScorable {
  /// Set this field to change the current score returned by `score`.
  pub(crate) score: f32,
  /// The value last supplied to `set_min_competitive_score`.
  pub(crate) min_competitive_score: f32,
}
impl Scorable for SimpleScorable {
  type Child<'a>
    = crate::core::search::dummy::dummy_scorable::DummyScorable
  where
    Self: 'a;

  fn score(&mut self) -> Result<f32> {
    Ok(self.score)
  }

  fn set_min_competitive_score(&mut self, min_score: f32) -> Result<()> {
    self.min_competitive_score = min_score;
    Ok(())
  }
}

impl FixedScore for SimpleScorable {}
