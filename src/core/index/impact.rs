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
use std::cmp::Ordering;
use std::fmt::Display;

/// A term frequency and norm used to bound scores. A bound may combine factors
/// that never occur together in an actual document.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Impact {
  /// Term frequency used for scoring.
  pub freq: i32,

  /// Encoded norm, compared as an unsigned value.
  pub norm: i64,
}

impl Impact {
  /// Stores the supplied frequency and encoded norm unchanged.
  pub fn new(freq: i32, norm: i64) -> Self {
    Self { freq, norm }
  }
}

impl Display for Impact {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "{{freq={},norm={}}}", self.freq, self.norm)
  }
}
impl PartialOrd for Impact {
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}
/// Order by increasing frequency. For equal frequencies, put the larger
/// unsigned norm first.
impl Ord for Impact {
  fn cmp(&self, other: &Self) -> Ordering {
    match self.freq.cmp(&other.freq) {
      Ordering::Equal => (other.norm as u64).cmp(&(self.norm as u64)),
      non_eq => non_eq,
    }
  }
}
