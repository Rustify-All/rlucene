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
use crate::core::search::similarities_impl::similarities::{SimScorer, SimScorerEnum2};
use crate::core::util::number::format_java_float;
use std::fmt::{self, Display, Formatter};

pub(super) trait IntervalScoreFunction: Eq + Hash + Display {
  type Scorer: SimScorer;

  fn scorer(&self, weight: f32) -> Self::Scorer;

  fn explain(&self, interval: &str, weight: f32, sloppy_freq: f32) -> Explanation;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IntervalScoreFunctionEnum {
  Saturation(SaturationFunction),
  Sigmoid(SigmoidFunction),
}

impl IntervalScoreFunctionEnum {
  pub(super) fn saturation_function(pivot: f32) -> Result<Self> {
    if pivot <= 0.0 || !pivot.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "pivot must be > 0, got: {}",
        format_java_float(pivot)
      )));
    }
    Ok(Self::Saturation(SaturationFunction::new(pivot)))
  }

  pub(super) fn sigmoid_function(pivot: f32, exp: f32) -> Result<Self> {
    if pivot <= 0.0 || !pivot.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "pivot must be > 0, got: {}",
        format_java_float(pivot)
      )));
    }
    if exp <= 0.0 || !exp.is_finite() {
      return Err(LuceneError::illegal_argument(format!(
        "exp must be > 0, got: {}",
        format_java_float(exp)
      )));
    }
    Ok(Self::Sigmoid(SigmoidFunction::new(pivot, exp)))
  }
}

pub(super) type IntervalSimScorer = SimScorerEnum2<SaturationScorer, SigmoidScorer>;

impl IntervalScoreFunction for IntervalScoreFunctionEnum {
  type Scorer = IntervalSimScorer;

  fn scorer(&self, weight: f32) -> Self::Scorer {
    match self {
      Self::Saturation(function) => SimScorerEnum2::A(function.scorer(weight)),
      Self::Sigmoid(function) => SimScorerEnum2::B(function.scorer(weight)),
    }
  }

  fn explain(&self, interval: &str, weight: f32, sloppy_freq: f32) -> Explanation {
    match self {
      Self::Saturation(function) => function.explain(interval, weight, sloppy_freq),
      Self::Sigmoid(function) => function.explain(interval, weight, sloppy_freq),
    }
  }
}

impl Hash for IntervalScoreFunctionEnum {
  fn hash<H: Hasher>(&self, state: &mut H) {
    match self {
      Self::Saturation(function) => function.hash(state),
      Self::Sigmoid(function) => function.hash(state),
    }
  }
}

impl Display for IntervalScoreFunctionEnum {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    match self {
      Self::Saturation(function) => function.fmt(f),
      Self::Sigmoid(function) => function.fmt(f),
    }
  }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SaturationFunction {
  pivot: f32,
}

impl SaturationFunction {
  fn new(pivot: f32) -> Self {
    Self { pivot }
  }
}

impl IntervalScoreFunction for SaturationFunction {
  type Scorer = SaturationScorer;

  fn scorer(&self, weight: f32) -> Self::Scorer {
    SaturationScorer {
      weight,
      pivot: self.pivot,
    }
  }

  fn explain(&self, interval: &str, weight: f32, sloppy_freq: f32) -> Explanation {
    let score = self.scorer(weight).score(sloppy_freq, 1);
    Explanation::match_(
      score,
      "Saturation function on interval frequency, computed as w * S / (S + k) from:",
      [
        Explanation::match_no_details(weight, "w, weight of this function"),
        Explanation::match_no_details(
          self.pivot,
          "k, pivot feature value that would give a score contribution equal to w/2",
        ),
        Explanation::match_no_details(
          sloppy_freq,
          format!("S, the sloppy frequency of the interval query {interval}"),
        ),
      ],
    )
  }
}

impl PartialEq for SaturationFunction {
  fn eq(&self, other: &Self) -> bool {
    self.pivot == other.pivot
  }
}

// The factory only accepts finite, positive values.
impl Eq for SaturationFunction {}

impl Hash for SaturationFunction {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.pivot.to_bits().hash(state);
  }
}

impl Display for SaturationFunction {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "SaturationFunction(pivot={})",
      format_java_float(self.pivot)
    )
  }
}

pub(super) struct SaturationScorer {
  weight: f32,
  pivot: f32,
}

impl SimScorer for SaturationScorer {
  fn score(&self, freq: f32, _norm: i64) -> f32 {
    // Rewrite f / (f + k) as 1 - k / (f + k) so the score does not decrease
    // with f in spite of rounding.
    self.weight * (1.0 - self.pivot / (self.pivot + freq))
  }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SigmoidFunction {
  pivot: f32,
  a: f32,
  pivot_pa: f64,
}

impl SigmoidFunction {
  fn new(pivot: f32, a: f32) -> Self {
    Self {
      pivot,
      a,
      pivot_pa: f64::from(pivot).powf(f64::from(a)),
    }
  }
}

impl IntervalScoreFunction for SigmoidFunction {
  type Scorer = SigmoidScorer;

  fn scorer(&self, weight: f32) -> Self::Scorer {
    SigmoidScorer {
      weight,
      a: self.a,
      pivot_pa: self.pivot_pa,
    }
  }

  fn explain(&self, interval: &str, weight: f32, sloppy_freq: f32) -> Explanation {
    let score = self.scorer(weight).score(sloppy_freq, 1);
    Explanation::match_(
      score,
      "Sigmoid function on interval frequency, computed as w * S^a / (S^a + k^a) from:",
      [
        Explanation::match_no_details(weight, "w, weight of this function"),
        Explanation::match_no_details(
          self.pivot,
          "k, pivot feature value that would give a score contribution equal to w/2",
        ),
        Explanation::match_no_details(
          self.a,
          "a, exponent, higher values make the function grow slower before k and faster after k",
        ),
        Explanation::match_no_details(
          sloppy_freq,
          format!("S, the sloppy frequency of the interval query {interval}"),
        ),
      ],
    )
  }
}

impl PartialEq for SigmoidFunction {
  fn eq(&self, other: &Self) -> bool {
    self.pivot == other.pivot && self.a == other.a
  }
}

impl Eq for SigmoidFunction {}

impl Hash for SigmoidFunction {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.pivot.to_bits().hash(state);
    self.a.to_bits().hash(state);
  }
}

impl Display for SigmoidFunction {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "SigmoidFunction(pivot={}, a={})",
      format_java_float(self.pivot),
      format_java_float(self.a)
    )
  }
}

pub(super) struct SigmoidScorer {
  weight: f32,
  a: f32,
  pivot_pa: f64,
}

impl SimScorer for SigmoidScorer {
  fn score(&self, freq: f32, _norm: i64) -> f32 {
    // Rewrite f^a / (f^a + k^a) as 1 - k^a / (f^a + k^a) so the score does
    // not decrease with f in spite of rounding.
    (f64::from(self.weight)
      * (1.0 - self.pivot_pa / (f64::from(freq).powf(f64::from(self.a)) + self.pivot_pa)))
      as f32
  }
}
