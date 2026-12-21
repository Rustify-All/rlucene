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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::mutable::mutable_value_double::MutableValueDouble;
use crate::core::util::mutable::mutable_value_float::MutableValueFloat;
use crate::core::util::mutable::mutable_value_int::MutableValueInt;
use crate::core::util::mutable::mutable_value_long::MutableValueLong;
use crate::core::util::mutable::mutable_value_str::MutableValueStr;
use crate::impl_from_for_enum;
use std::cmp::Ordering;
use std::fmt::{self, Display, Formatter};

/// Base class for all mutable values.
///
/// For concrete values, Rust enforces Java's class check at compile time.
pub trait MutableValue: Sized + Display + HashCode + PartialEq {
  type Object;

  fn copy(&mut self, source: &Self) -> Result<()>;

  fn duplicate(&self) -> Result<Self>;

  fn equals_same_type(&self, other: &Self) -> bool;

  fn compare_same_type(&self, other: &Self) -> Ordering;

  fn to_object(&self) -> Result<Option<Self::Object>>;

  fn exists(&self) -> bool;

  /// Java's floating-point comparison distinguishes signed zeros and orders
  /// NaNs together, even though `equals_same_type` uses numeric equality.
  fn compare_to(&self, other: &Self) -> Ordering {
    self.compare_same_type(other)
  }
}

/// Native objects returned by value sources with different result types.
#[derive(Clone, Debug, PartialEq)]
pub enum ValueObject {
  Double(f64),
  Float(f32),
  Int(i32),
  Long(i64),
  Str(String),
}

impl_from_for_enum!(ValueObject,
  f64 => Double,
  f32 => Float,
  i32 => Int,
  i64 => Long,
  String => Str,
);

/// Mutable values used by heterogeneous function arguments.
#[derive(Clone, Debug, PartialEq)]
pub enum MutableValueEnum {
  Double(MutableValueDouble),
  Float(MutableValueFloat),
  Int(MutableValueInt),
  Long(MutableValueLong),
  Str(MutableValueStr),
}

macro_rules! dispatch_mutable_value {
  ($value:expr, |$v:ident| $body:expr) => {
    match $value {
      Self::Double($v) => $body,
      Self::Float($v) => $body,
      Self::Int($v) => $body,
      Self::Long($v) => $body,
      Self::Str($v) => $body,
    }
  };
}

impl MutableValue for MutableValueEnum {
  type Object = ValueObject;

  fn copy(&mut self, source: &Self) -> Result<()> {
    match (self, source) {
      (Self::Double(to), Self::Double(from)) => to.copy(from),
      (Self::Float(to), Self::Float(from)) => to.copy(from),
      (Self::Int(to), Self::Int(from)) => to.copy(from),
      (Self::Long(to), Self::Long(from)) => to.copy(from),
      (Self::Str(to), Self::Str(from)) => to.copy(from),
      _ => Err(LuceneError::illegal_argument(
        "incompatible mutable value types",
      )),
    }
  }

  fn duplicate(&self) -> Result<Self> {
    Ok(match self {
      Self::Double(v) => Self::Double(v.duplicate()?),
      Self::Float(v) => Self::Float(v.duplicate()?),
      Self::Int(v) => Self::Int(v.duplicate()?),
      Self::Long(v) => Self::Long(v.duplicate()?),
      Self::Str(v) => Self::Str(v.duplicate()?),
    })
  }

  fn equals_same_type(&self, other: &Self) -> bool {
    self == other
  }

  fn compare_same_type(&self, other: &Self) -> Ordering {
    match (self, other) {
      (Self::Double(a), Self::Double(b)) => a.compare_same_type(b),
      (Self::Float(a), Self::Float(b)) => a.compare_same_type(b),
      (Self::Int(a), Self::Int(b)) => a.compare_same_type(b),
      (Self::Long(a), Self::Long(b)) => a.compare_same_type(b),
      (Self::Str(a), Self::Str(b)) => a.compare_same_type(b),
      // Java compares different classes by identity hash, then by class name.
      // Rust has no Class object, so use the class names directly.
      _ => {
        let class_name = |value: &Self| match value {
          Self::Double(_) => "MutableValueDouble",
          Self::Float(_) => "MutableValueFloat",
          Self::Int(_) => "MutableValueInt",
          Self::Long(_) => "MutableValueLong",
          Self::Str(_) => "MutableValueStr",
        };
        class_name(self).cmp(class_name(other))
      },
    }
  }

  fn to_object(&self) -> Result<Option<ValueObject>> {
    dispatch_mutable_value!(self, |v| Ok(v.to_object()?.map(ValueObject::from)))
  }

  fn exists(&self) -> bool {
    dispatch_mutable_value!(self, |v| v.exists())
  }
}

impl HashCode for MutableValueEnum {
  fn hash_code(&self) -> i32 {
    dispatch_mutable_value!(self, |v| v.hash_code())
  }
}

impl Display for MutableValueEnum {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    dispatch_mutable_value!(self, |v| Display::fmt(v, f))
  }
}
