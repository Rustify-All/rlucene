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
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Per-segment, per-document `f64` values, which can be calculated at
/// search-time.
pub trait DoubleValues {
  /// Get the `f64` value for the current document.
  ///
  /// Borrow the scores for this call only so the scorer can own its values
  /// without borrowing itself.
  /// Pass `None` when the source does not need scores.
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64>;

  /// Advance this instance to the given document id.
  ///
  /// # Returns
  /// `true` if there is a value for this document.
  fn advance_exact(&mut self, doc: i32) -> Result<bool>;
}

impl<T> DoubleValues for Box<T>
where
  T: DoubleValues + ?Sized,
{
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    self.as_mut().double_value(scores)
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.as_mut().advance_exact(doc)
  }
}

/// A missing value source for a leaf behaves like [`EMPTY`].
impl<V: DoubleValues> DoubleValues for Option<V> {
  #[inline]
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    match self {
      Some(values) => values.double_value(scores),
      None => EmptyDoubleValues.double_value(scores),
    }
  }

  #[inline]
  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    match self {
      Some(values) => values.advance_exact(doc),
      None => Ok(false),
    }
  }
}

/// Returns a view whose `advance_exact` succeeds with `true` even for a missing
/// value. In that case `double_value` returns `missing_value`.
pub fn with_default<T>(in_: T, missing_value: f64) -> WithDefaultDoubleValues<T>
where
  T: DoubleValues,
{
  WithDefaultDoubleValues {
    in_,
    missing_value,
    has_value: false,
  }
}

pub struct WithDefaultDoubleValues<T> {
  in_: T,
  missing_value: f64,
  has_value: bool,
}

impl<T> DoubleValues for WithDefaultDoubleValues<T>
where
  T: DoubleValues,
{
  fn double_value(&mut self, scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    if self.has_value {
      self.in_.double_value(scores)
    } else {
      Ok(self.missing_value)
    }
  }

  fn advance_exact(&mut self, doc: i32) -> Result<bool> {
    self.has_value = self.in_.advance_exact(doc)?;
    Ok(true)
  }
}

/// An empty [`DoubleValues`] instance that always returns `false` from
/// [`advance_exact`](DoubleValues::advance_exact).
#[derive(Debug, Clone, Copy, Default)]
pub struct EmptyDoubleValues;

impl DoubleValues for EmptyDoubleValues {
  fn double_value(&mut self, _scores: Option<&mut dyn DoubleValues>) -> Result<f64> {
    Err(LuceneError::unsupported_operation(""))
  }

  fn advance_exact(&mut self, _doc: i32) -> Result<bool> {
    Ok(false)
  }
}

/// Empty double values. `advance_exact` always returns `Ok(false)`.
pub const EMPTY: EmptyDoubleValues = EmptyDoubleValues;
