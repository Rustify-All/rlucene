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

use super::average_payload_function::AveragePayloadFunction;
use super::max_payload_function::MaxPayloadFunction;
use super::min_payload_function::MinPayloadFunction;
use super::sum_payload_function::SumPayloadFunction;
use crate::core::search::explanation::Explanation;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::mem::discriminant;
use std::sync::Arc;

/// Defines how a [`PayloadScoreQuery`](super::payload_score_query::PayloadScoreQuery)
/// aggregates the cumulative payload scores for a document.
///
/// This trait and its implementations are experimental and subject to change.
pub trait PayloadFunction: Send + Sync {
  /// Calculates the cumulative score for a document and field up to the
  /// current payload.
  ///
  /// - `doc_id` is the current document.
  /// - `field` is the field of the matching span.
  /// - `start` and `end` are the positions of the matching span.
  /// - `num_payloads_seen` is the number of payloads processed so far.
  /// - `current_score` is the cumulative score before this payload.
  /// - `current_payload_score` is the score for this payload.
  ///
  /// Returns the updated score. See [`Spans`](crate::queries::span::spans::Spans)
  /// for the positions of the matching spans.
  #[allow(clippy::too_many_arguments)]
  fn current_score(
    &self,
    doc_id: i32,
    field: &str,
    start: i32,
    end: i32,
    num_payloads_seen: i32,
    current_score: f32,
    current_payload_score: f32,
  ) -> f32;

  /// Calculates the final score for the payloads seen in a document and field.
  ///
  /// - `doc_id` is the current document.
  /// - `field` is the field of the matching spans.
  /// - `num_payloads_seen` is the total number of payloads processed.
  /// - `payload_score` is the accumulated raw score.
  fn doc_score(&self, doc_id: i32, field: &str, num_payloads_seen: i32, payload_score: f32) -> f32;

  /// Explains the final payload score for the document and field.
  fn explain(
    &self,
    doc_id: i32,
    field: &str,
    num_payloads_seen: i32,
    payload_score: f32,
  ) -> Explanation {
    Explanation::match_no_details(
      self.doc_score(doc_id, field, num_payloads_seen, payload_score),
      format!("{}.docScore()", self.name()),
    )
  }

  /// Returns the simple name used in query descriptions and explanations.
  fn name(&self) -> &'static str {
    let name = std::any::type_name::<Self>();
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
  }
}

/// The shared function used by a custom payload scorer.
#[doc(hidden)]
pub type CustomPayloadFunction = Arc<dyn PayloadFunction>;

impl PayloadFunction for CustomPayloadFunction {
  fn current_score(
    &self,
    doc_id: i32,
    field: &str,
    start: i32,
    end: i32,
    num_payloads_seen: i32,
    current_score: f32,
    current_payload_score: f32,
  ) -> f32 {
    self.as_ref().current_score(
      doc_id,
      field,
      start,
      end,
      num_payloads_seen,
      current_score,
      current_payload_score,
    )
  }

  fn doc_score(&self, doc_id: i32, field: &str, num_payloads_seen: i32, payload_score: f32) -> f32 {
    self
      .as_ref()
      .doc_score(doc_id, field, num_payloads_seen, payload_score)
  }

  fn explain(
    &self,
    doc_id: i32,
    field: &str,
    num_payloads_seen: i32,
    payload_score: f32,
  ) -> Explanation {
    self
      .as_ref()
      .explain(doc_id, field, num_payloads_seen, payload_score)
  }

  fn name(&self) -> &'static str {
    self.as_ref().name()
  }
}

/// A built-in or shared custom payload aggregation function.
///
/// Custom functions compare and hash by shared instance identity.
#[derive(Clone)]
pub enum PayloadFunctionEnum {
  Average,
  Min,
  Max,
  Sum,
  Custom(Arc<dyn PayloadFunction>),
}

impl PayloadFunctionEnum {
  pub fn custom<F: PayloadFunction + 'static>(function: F) -> Self {
    Self::Custom(Arc::new(function))
  }
}

macro_rules! dispatch_function {
  ($function:expr, $method:ident($($arg:expr),* $(,)?)) => {
    match $function {
      Self::Average => AveragePayloadFunction.$method($($arg),*),
      Self::Min => MinPayloadFunction.$method($($arg),*),
      Self::Max => MaxPayloadFunction.$method($($arg),*),
      Self::Sum => SumPayloadFunction.$method($($arg),*),
      Self::Custom(function) => function.$method($($arg),*),
    }
  };
}

impl PayloadFunction for PayloadFunctionEnum {
  fn current_score(
    &self,
    doc_id: i32,
    field: &str,
    start: i32,
    end: i32,
    num_payloads_seen: i32,
    current_score: f32,
    current_payload_score: f32,
  ) -> f32 {
    dispatch_function!(
      self,
      current_score(
        doc_id,
        field,
        start,
        end,
        num_payloads_seen,
        current_score,
        current_payload_score,
      )
    )
  }

  fn doc_score(&self, doc_id: i32, field: &str, num_payloads_seen: i32, payload_score: f32) -> f32 {
    dispatch_function!(
      self,
      doc_score(doc_id, field, num_payloads_seen, payload_score)
    )
  }

  fn explain(
    &self,
    doc_id: i32,
    field: &str,
    num_payloads_seen: i32,
    payload_score: f32,
  ) -> Explanation {
    dispatch_function!(
      self,
      explain(doc_id, field, num_payloads_seen, payload_score)
    )
  }

  fn name(&self) -> &'static str {
    dispatch_function!(self, name())
  }
}

impl From<AveragePayloadFunction> for PayloadFunctionEnum {
  fn from(_: AveragePayloadFunction) -> Self {
    Self::Average
  }
}

impl From<MinPayloadFunction> for PayloadFunctionEnum {
  fn from(_: MinPayloadFunction) -> Self {
    Self::Min
  }
}

impl From<MaxPayloadFunction> for PayloadFunctionEnum {
  fn from(_: MaxPayloadFunction) -> Self {
    Self::Max
  }
}

impl From<SumPayloadFunction> for PayloadFunctionEnum {
  fn from(_: SumPayloadFunction) -> Self {
    Self::Sum
  }
}

impl PartialEq for PayloadFunctionEnum {
  fn eq(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::Custom(function), Self::Custom(other_function)) => {
        Arc::ptr_eq(function, other_function)
      },
      _ => discriminant(self) == discriminant(other),
    }
  }
}

impl Eq for PayloadFunctionEnum {}

impl Hash for PayloadFunctionEnum {
  fn hash<H: Hasher>(&self, state: &mut H) {
    discriminant(self).hash(state);
    if let Self::Custom(function) = self {
      Arc::as_ptr(function).cast::<()>().hash(state);
    }
  }
}

impl fmt::Debug for PayloadFunctionEnum {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Display::fmt(self, formatter)
  }
}

impl fmt::Display for PayloadFunctionEnum {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter.write_str(self.name())
  }
}
