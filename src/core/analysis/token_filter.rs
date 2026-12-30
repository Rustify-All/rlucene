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
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
/// A [`TokenFilter`] is a [`TokenStream`] whose input is another [`TokenStream`].
/// Filters must implement [`TokenStream::increment_token`].
pub trait TokenFilter: TokenStream {}

pub struct TokenFilterBase<T> {
  /// The source of tokens for this filter.
  pub input: T,
}
impl<T> TokenFilterBase<T> {
  /// Stores the input stream. The enclosing filter implements token
  /// selection or transformation and shares the input's attributes.
  pub fn new(input: T) -> Self {
    TokenFilterBase { input }
  }
}

impl<T> Closeable for TokenFilterBase<T>
where
  T: TokenStream,
{
  /// Closes the input stream. Filters with their own cleanup must also forward this call.
  fn close(&mut self) -> Result<()> {
    self.input.close()
  }
}

impl<T> TokenStream for TokenFilterBase<T>
where
  T: TokenStream,
{
  type Attrs = T::Attrs;

  /// Ends the input stream. Call this first before performing filter-specific end processing.
  fn end(&mut self) -> Result<()> {
    self.input.end()
  }

  /// Resets the input stream. Stateful filters must also forward this call when resetting.
  fn reset(&mut self) -> Result<()> {
    self.input.reset()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.input.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.input.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.input.get_attribute_source_mut()
  }
}
