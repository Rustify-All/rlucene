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
use super::position_span::PositionSpan;
use super::weighted_term::WeightedTerm;
use std::ops::{Deref, DerefMut};

/// A term, its weight and the positions used to score it.
pub struct WeightedSpanTerm {
  weighted_term: WeightedTerm,
  pub(super) position_sensitive: bool,
  position_spans: Vec<PositionSpan>,
}

impl WeightedSpanTerm {
  pub fn new<S: Into<String>>(weight: f32, term: S) -> Self {
    Self {
      weighted_term: WeightedTerm::new(weight, term),
      position_sensitive: false,
      position_spans: Vec::new(),
    }
  }

  pub fn with_position_sensitive<S: Into<String>>(
    weight: f32,
    term: S,
    position_sensitive: bool,
  ) -> Self {
    Self {
      weighted_term: WeightedTerm::new(weight, term),
      position_sensitive,
      position_spans: Vec::new(),
    }
  }

  /// Checks the supplied position against the valid term positions.
  /// Returns true if and only if this term is a hit at this position.
  pub fn check_position(&self, position: i32) -> bool {
    // Keeping the position spans in a priority queue might be slightly faster.
    // That would allow an early exit without checking each position span.
    for pos_span in &self.position_spans {
      if position >= pos_span.start && position <= pos_span.end {
        return true;
      }
    }
    false
  }

  pub fn add_position_spans(&mut self, position_spans: &[PositionSpan]) {
    self.position_spans.extend_from_slice(position_spans);
  }

  pub fn is_position_sensitive(&self) -> bool {
    self.position_sensitive
  }

  pub fn set_position_sensitive(&mut self, position_sensitive: bool) {
    self.position_sensitive = position_sensitive;
  }

  pub fn get_position_spans(&self) -> &[PositionSpan] {
    &self.position_spans
  }
}

impl Deref for WeightedSpanTerm {
  type Target = WeightedTerm;

  fn deref(&self) -> &WeightedTerm {
    &self.weighted_term
  }
}

impl DerefMut for WeightedSpanTerm {
  fn deref_mut(&mut self) -> &mut WeightedTerm {
    &mut self.weighted_term
  }
}
