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
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Filters an input token stream using [`FilteringTokenFilterBase::accept`].
/// [`TokenStream::increment_token`] carries the position increments of skipped
/// tokens over to the next accepted token. Any trailing gap is applied at
/// the end of the stream.
pub struct FilteringTokenFilter<T, V>
where
  T: TokenStream,
  V: FilteringTokenFilterBase,
{
  skipped_positions: i32,
  pub(crate) base: TokenFilterBase<T>,
  sub: V,
}
impl<T, V> FilteringTokenFilter<T, V>
where
  T: TokenStream,
  V: FilteringTokenFilterBase,
{
  /// Creates a filter that consumes `input` and uses `sub` to decide which tokens to keep.
  pub fn new(mut input: T, sub: V) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
    Self {
      skipped_positions: 0,
      base: TokenFilterBase::new(input),
      sub,
    }
  }

  /// Borrows the input and the token predicate for a prepared stream.
  #[cfg(not(test))]
  pub(crate) fn borrow_input(&mut self) -> (&mut T, &V) {
    (&mut self.base.input, &self.sub)
  }
}

impl<T, V> Drop for FilteringTokenFilter<T, V>
where
  T: TokenStream,
  V: FilteringTokenFilterBase,
{
  fn drop(&mut self) {
    let _ = self.close();
  }
}

impl<T, V> Closeable for FilteringTokenFilter<T, V>
where
  T: TokenStream,
  V: FilteringTokenFilterBase,
{
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T, V> TokenStream for FilteringTokenFilter<T, V>
where
  T: TokenStream,
  V: FilteringTokenFilterBase,
{
  type Attrs = T::Attrs;

  #[inline(always)]
  fn increment_token(&mut self) -> Result<bool> {
    self.skipped_positions = 0;
    let attributes = self.base.input.get_attribute_source();
    if !attributes.has_attribute(AttributeKey::PositionIncrement) {
      return Err(LuceneError::illegal_state(
        "PositionIncrementAttribute is missing",
      ));
    }
    loop {
      if !self.base.input.increment_token()? {
        break;
      }
      let att = self.base.input.get_attribute_source_mut();
      if self.sub.accept(att)? {
        if self.skipped_positions != 0 {
          att.add_position_increment(self.skipped_positions)?;
        }
        return Ok(true);
      }
      self.skipped_positions += att.get_position_increment()?;
    }
    // End of stream reached.
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()?;
    self
      .base
      .input
      .get_attribute_source_mut()
      .add_position_increment(self.skipped_positions)
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.skipped_positions = 0;
    Ok(())
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.input.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.input.get_attribute_source_mut()
  }
}

impl<T, V> TokenFilter for FilteringTokenFilter<T, V>
where
  T: TokenStream,
  V: FilteringTokenFilterBase,
{
}

/// Supplies the token selection predicate for [`FilteringTokenFilter`].
pub trait FilteringTokenFilterBase {
  /// Returns whether the current input token should be emitted by `increment_token`.
  fn accept<A: TokenStreamAttributes>(&self, att: &A) -> Result<bool>;
}

impl<V: FilteringTokenFilterBase> FilteringTokenFilterBase for &V {
  #[inline]
  fn accept<A: TokenStreamAttributes>(&self, att: &A) -> Result<bool> {
    (**self).accept(att)
  }
}
