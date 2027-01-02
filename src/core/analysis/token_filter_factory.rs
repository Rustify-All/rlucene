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
use crate::core::analysis::token_stream::TokenStream;

/// Creates filters for analysis and normalization.
pub trait TokenFilterFactory {
  /// The stream produced by [`Self::create`]. Most filters share their input attributes.
  /// Graph concatenation consumes the entire input before emitting paths, so its output
  /// uses a separate attribute source.
  type Stream<T: TokenStream>: TokenStream;
  /// Token stream produced during normalization.
  type Normalized<T: TokenStream>: TokenStream<Attrs = T::Attrs>;

  /// Transforms an input token stream.
  fn create<T: TokenStream>(&self, input: T) -> Self::Stream<T>;

  /// Wraps the stream for query-term normalization. Factories whose filters only make sense
  /// during analysis can return the input unchanged.
  fn normalize<T: TokenStream>(&self, input: T) -> Self::Normalized<T>;
}
