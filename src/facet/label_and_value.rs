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
use crate::core::util::HashCode;
use crate::core::util::bit_util::BitUtil;
use crate::core::util::number::{Number, format_java_float};
use crate::facet::taxonomy::facet_label::string_hash_code;
use num_bigint::{BigInt, Sign};
use std::fmt::{self, Display, Formatter};
use std::hash::{Hash, Hasher};

/// One label and its value, usually part of a [`FacetResult`](super::FacetResult).
#[derive(Debug, Clone)]
pub struct LabelAndValue {
  /// Facet label.
  pub label: String,
  /// Value associated with this label.
  pub value: Number,
  /// Number of occurrences of this label.
  pub count: i32,
}

impl LabelAndValue {
  /// Uses the value as the count when no separate count is supplied.
  pub fn new<L, V>(label: L, value: V) -> Self
  where
    L: Into<String>,
    V: FacetValue,
  {
    let count = value.int_value();
    Self {
      label: label.into(),
      value: value.into(),
      count,
    }
  }

  /// Creates a label with an explicit value and occurrence count.
  pub fn with_count<L, V>(label: L, value: V, count: i32) -> Self
  where
    L: Into<String>,
    V: Into<Number>,
  {
    Self {
      label: label.into(),
      value: value.into(),
      count,
    }
  }
}

impl Display for LabelAndValue {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    write!(f, "{} ({})", self.label, DisplayNumber(&self.value))
  }
}

impl PartialEq for LabelAndValue {
  fn eq(&self, other: &Self) -> bool {
    self.label == other.label && self.value == other.value
  }
}

impl Eq for LabelAndValue {}

impl HashCode for LabelAndValue {
  fn hash_code(&self) -> i32 {
    string_hash_code(&self.label).wrapping_add(1439i32.wrapping_mul(number_hash_code(&self.value)))
  }
}

impl Hash for LabelAndValue {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.label.hash(state);
    self.value.hash(state);
  }
}

/// Supplies Java's `Number.intValue()` conversion before a count is stored in a result.
pub trait FacetValue: Into<Number> {
  /// Narrows this value to a signed 32-bit count.
  fn int_value(&self) -> i32;
}

macro_rules! primitive_facet_value {
  ($($ty:ty),+) => {
    $(
      impl FacetValue for $ty {
        fn int_value(&self) -> i32 {
          *self as i32
        }
      }
    )+
  };
}

primitive_facet_value!(u8, i16, i32, i64, f32, f64);

impl FacetValue for BigInt {
  fn int_value(&self) -> i32 {
    let low = self.iter_u32_digits().next().unwrap_or(0) as i32;
    if self.sign() == Sign::Minus {
      low.wrapping_neg()
    } else {
      low
    }
  }
}

impl FacetValue for Number {
  fn int_value(&self) -> i32 {
    match self {
      Self::U8(n) => n.int_value(),
      Self::I16(n) => n.int_value(),
      Self::I32(n) => *n,
      Self::I64(n) => n.int_value(),
      Self::F32(n) => n.int_value(),
      Self::F64(n) => n.int_value(),
      Self::BigInt(n) => n.int_value(),
    }
  }
}

pub(super) struct DisplayNumber<'a>(pub(super) &'a Number);

impl Display for DisplayNumber<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    match self.0 {
      Number::F32(n) => f.write_str(&format_java_float(*n)),
      Number::F64(n) => f.write_str(&format_java_float(*n)),
      n => n.fmt(f),
    }
  }
}

pub(super) fn number_hash_code(value: &Number) -> i32 {
  match value {
    Number::U8(n) => i32::from(*n),
    Number::I16(n) => i32::from(*n),
    Number::I32(n) => *n,
    Number::I64(n) => n.hash_code(),
    Number::F32(n) => BitUtil::float_to_int_bits(*n),
    Number::F64(n) => BitUtil::double_to_long_bits(*n).hash_code(),
    Number::BigInt(n) => {
      let hash = n
        .iter_u32_digits()
        .rev()
        .fold(0i32, |h, word| h.wrapping_mul(31).wrapping_add(word as i32));
      if n.sign() == Sign::Minus {
        hash.wrapping_neg()
      } else {
        hash
      }
    },
  }
}
