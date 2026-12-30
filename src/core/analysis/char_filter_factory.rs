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
use crate::core::analysis::reader::Reader;

/// Wraps a reader with a character filter.
pub trait CharFilterFactory: Send + Sync {
  /// Reader produced during analysis.
  type Output<R: Reader>: Reader;
  /// Reader produced during normalization. Use `R` to pass the input through.
  type Normalized<R: Reader>: Reader;

  /// Creates a reader for analysis.
  fn create<R: Reader>(&self, input: R) -> Self::Output<R>;

  /// Returns the input unchanged or applies character filters for normalization.
  fn normalize<R: Reader>(&self, input: R) -> Self::Normalized<R>;
}
