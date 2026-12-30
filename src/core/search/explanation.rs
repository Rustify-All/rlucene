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
use std::borrow::Cow;
use std::fmt;
use std::hash::Hash;

use crate::core::util::number::{Number, format_java_float};
/// Describes a match or non-match and the calculation of its value for a document.
#[derive(Clone)]
pub struct Explanation {
  matched: bool,
  pub(crate) value: Number,
  description: Cow<'static, str>,
  details: Vec<Explanation>,
}

impl Explanation {
  /// Creates an explanation with its match status, value, description and
  /// the subordinate explanations that contributed to the result.
  fn new<N, S>(matched: bool, value: N, description: S, details: Vec<Explanation>) -> Self
  where
    N: Into<Number>,
    S: Into<Cow<'static, str>>,
  {
    Explanation {
      matched,
      value: value.into(),
      description: description.into(),
      details,
    }
  }
  /// Indicates whether or not this Explanation models a match.
  pub fn is_match(&self) -> bool {
    self.matched
  }
  /// The value assigned to this explanation node.
  pub fn get_value(&self) -> &Number {
    &self.value
  }
  /// A description of this explanation node.
  pub fn get_description(&self) -> &str {
    &self.description
  }

  fn get_summary<W: fmt::Write + ?Sized>(&self, buffer: &mut W) -> fmt::Result {
    match self.get_value() {
      Number::F32(value) => buffer.write_str(&format_java_float(*value))?,
      Number::F64(value) => buffer.write_str(&format_java_float(*value))?,
      value => write!(buffer, "{value}")?,
    }
    write!(buffer, " = {}", self.get_description())
  }
  /// The sub-nodes of this explanation node.
  pub fn get_details(&self) -> &[Explanation] {
    &self.details
  }
  /// Writes the value and description, then indents each level of child explanations
  /// by two more spaces.
  fn to_string_with_depth<W: fmt::Write + ?Sized>(
    &self,
    depth: usize,
    buffer: &mut W,
  ) -> fmt::Result {
    for _ in 0..depth {
      buffer.write_str("  ")?;
    }
    self.get_summary(buffer)?;
    buffer.write_char('\n')?;

    for detail in &self.details {
      detail.to_string_with_depth(depth + 1, buffer)?;
    }

    Ok(())
  }
  /// Explains a match without child explanations. `value` is the contribution
  /// to the document score and `description` explains how it was computed.
  pub fn match_no_details<N, S>(value: N, description: S) -> Explanation
  where
    N: Into<Number>,
    S: Into<Cow<'static, str>>,
  {
    Self::match_(value, description, vec![])
  }
  /// Create a new explanation for a match.
  ///
  /// # Arguments
  ///
  /// * `value` - The contribution to the score of the document.
  /// * `description` - How `value` was computed.
  /// * `details` - Sub explanations that contributed to this explanation.
  pub fn match_<N, S, I>(value: N, description: S, details: I) -> Explanation
  where
    N: Into<Number>,
    S: Into<Cow<'static, str>>,
    I: IntoIterator<Item = Explanation>,
  {
    let details = details.into_iter().collect::<Vec<Explanation>>();
    Explanation::new(true, value, description, details)
  }
  /// Explains why the document did not match, with no child explanations.
  pub fn no_match_no_details<S>(description: S) -> Explanation
  where
    S: Into<Cow<'static, str>>,
  {
    Self::no_match(description, vec![])
  }
  /// Explains a non-match with value `0.0f32` and the supplied child explanations.
  pub fn no_match<S, I>(description: S, details: I) -> Explanation
  where
    S: Into<Cow<'static, str>>,
    I: IntoIterator<Item = Explanation>,
  {
    let details = details.into_iter().collect::<Vec<Explanation>>();
    Explanation::new(false, Number::F32(0.0), description, details)
  }

  pub fn error_explanation<S>(description: S) -> Explanation
  where
    S: Into<Cow<'static, str>>,
  {
    Explanation::match_no_details(0, description)
  }
}
impl PartialEq for Explanation {
  fn eq(&self, other: &Self) -> bool {
    self.matched == other.matched
      && self.value == other.value
      && self.description == other.description
      && self.details == other.details
  }
}
impl Hash for Explanation {
  fn hash<H>(&self, state: &mut H)
  where
    H: std::hash::Hasher,
  {
    self.matched.hash(state);
    self.value.hash(state);
    self.description.hash(state);
    self.details.hash(state);
  }
}

impl Eq for Explanation {}
impl fmt::Display for Explanation {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    self.to_string_with_depth(0, f)
  }
}
