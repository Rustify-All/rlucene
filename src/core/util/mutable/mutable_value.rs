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
use crate::core::util::error::lucene_error::Result;
use std::cmp::Ordering;
use std::fmt::Display;

/// Base class for all mutable values.
///
/// `PartialEq` and `compare_to` take the same concrete type, so Java's class
/// check is enforced at compile time.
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
