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
use crate::core::index::BytesRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::vector_util::VectorUtil;
use std::fmt;

/// Pairs a term with its floating-point embedding. The model normalizes the vector on insertion.
#[derive(Debug, Clone)]
pub struct TermAndVector {
  /// Term bytes used for dictionary lookup.
  pub term: BytesRef<Vec<u8>>,
  /// Vector components in model order.
  pub vector: Vec<f32>,
}

impl TermAndVector {
  /// Takes ownership of the term and vector without changing the components.
  pub fn new(term: BytesRef<Vec<u8>>, vector: Vec<f32>) -> Self {
    Self { term, vector }
  }

  /// Returns the number of vector components.
  pub fn size(&self) -> usize {
    self.vector.len()
  }

  /// Returns the pair after L2 normalization in place. A zero-norm vector cannot be normalized
  /// and returns an error.
  pub fn normalize_vector(mut self) -> Result<Self> {
    VectorUtil::l2normalize(&mut self.vector)?;
    Ok(self)
  }
}

impl fmt::Display for TermAndVector {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "{} [",
      String::from_utf8_lossy(self.term.as_byte_slice())
    )?;
    for (index, &value) in self.vector.iter().enumerate() {
      if !value.is_finite() {
        f.write_str(&crate::core::util::number::format_java_float(value))?;
      } else if value.fract() == 0.0 {
        // Formatter uses the shortest decimal of the widened float, even for large integers.
        write!(f, "{}.000", f64::from(value))?;
      } else {
        // Java Formatter rounds decimal ties away from zero.
        let rounded = (f64::from(value) * 1000.0).round() / 1000.0;
        write!(f, "{rounded:.3}")?;
      }
      f.write_str(if index + 1 == self.vector.len() {
        "]"
      } else {
        ","
      })?;
    }
    Ok(())
  }
}
