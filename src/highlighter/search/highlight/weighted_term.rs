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
/// A term and the weight used to score it.
pub struct WeightedTerm {
  pub(super) weight: f32,  // Multiplier.
  pub(super) term: String, // Stemmed form.
}

impl WeightedTerm {
  pub fn new<S: Into<String>>(weight: f32, term: S) -> Self {
    Self {
      weight,
      term: term.into(),
    }
  }

  /// Returns the stemmed term.
  pub fn get_term(&self) -> &str {
    &self.term
  }

  /// Returns the weight associated with this term.
  pub fn get_weight(&self) -> f32 {
    self.weight
  }

  /// Sets the stemmed term.
  pub fn set_term<S: Into<String>>(&mut self, term: S) {
    self.term = term.into();
  }

  /// Sets the weight associated with this term.
  pub fn set_weight(&mut self, weight: f32) {
    self.weight = weight;
  }
}
