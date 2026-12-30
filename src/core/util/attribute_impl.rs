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
use crate::core::util::attribute::Attribute;
use crate::core::util::error::lucene_error::Result;

/// Mutable attribute state with a fallible [`Self::copy_to`] operation. The
/// associated type identifies its copy target. Cloning, when supported, is
/// provided separately.
pub trait AttributeImpl: Attribute {
  /// Resets every attribute supplied by this implementation to its default value.
  fn clear(&mut self);

  /// Resets all supplied attributes to their values at the end of a field.
  /// The default implementation calls [`Self::clear`].
  fn end(&mut self) {
    self.clear()
  }
  type AttributeImpl: AttributeImpl;
  /// Copies all attribute values into `other`. The target must support every
  /// attribute supplied by this implementation.
  fn copy_to(&self, other: &mut Self::AttributeImpl) -> Result<()>;
}
