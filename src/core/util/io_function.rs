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
use crate::core::util::error::lucene_error::Result;
/// A fallible function on an input of type `T`, with mutable context `C`.
/// It can report I/O errors while producing its result of type `R`.
pub trait IOFunction<T, C, R> {
  /// Applies the function to `input` with the supplied context and propagates
  /// any error encountered while producing the result.
  fn apply(&mut self, input: &T, context: &mut C) -> Result<R>;
}
