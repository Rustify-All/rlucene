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
use crate::core::analysis::token_filter::TokenFilterBase;
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::util::attribute_source::{AttributeKey, AttributeSource};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Tracks positions for filters that select a subset of the input tokens. The enclosing filter
/// supplies its predicate to [`Self::increment_token`] and shares the input attributes.
pub struct FilteringTokenFilter<T: TokenStream> {
  skipped_positions: i32,
  base: TokenFilterBase<T>,
}

impl<T: TokenStream> FilteringTokenFilter<T> {
  /// Registers the position increment before the enclosing filter adds its attributes.
  pub fn new(mut input: T) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
    Self {
      skipped_positions: 0,
      base: TokenFilterBase::new(input),
    }
  }

  /// Borrows the stream whose attributes this filter shares.
  pub fn input(&self) -> &T {
    &self.base.input
  }

  /// Borrows the input for attribute registration or reader replacement.
  pub fn input_mut(&mut self) -> &mut T {
    &mut self.base.input
  }

  /// Advances until `accept` keeps a token or the input ends. Adds the accumulated position
  /// increments of rejected tokens to the next accepted token. If none follows, [`Self::end`]
  /// applies the remaining gap.
  #[inline(always)]
  pub fn increment_token<F>(&mut self, mut accept: F) -> Result<bool>
  where
    F: FnMut(&T::Attrs) -> Result<bool>,
  {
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
      if accept(att)? {
        if self.skipped_positions != 0 {
          att.add_position_increment(self.skipped_positions)?;
        }
        return Ok(true);
      }
      // Sum the actual increments. Alternatives at one position may have zero increment and the
      // input may already contain gaps.
      self.skipped_positions += att.get_position_increment()?;
    }
    // Keep the trailing gap until the input has supplied its final position in `end`.
    Ok(false)
  }

  /// Resets the input before clearing any pending gap.
  pub fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.skipped_positions = 0;
    Ok(())
  }

  /// Adds the gap left by trailing rejected tokens to the input's final position.
  pub fn end(&mut self) -> Result<()> {
    self.base.end()?;
    self
      .base
      .input
      .get_attribute_source_mut()
      .add_position_increment(self.skipped_positions)
  }
}

impl<T: TokenStream> Drop for FilteringTokenFilter<T> {
  fn drop(&mut self) {
    let _ = self.close();
  }
}

impl<T: TokenStream> Closeable for FilteringTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

// Delegate the shared stream operations to the field that owns the input and skipped positions.
// The enclosing filter implements `increment_token` with its own predicate.
macro_rules! delegate_filtering_token_filter {
  ($field:ident) => {
    fn reset(&mut self) -> $crate::core::util::error::lucene_error::Result<()> {
      self.$field.reset()
    }

    fn end(&mut self) -> $crate::core::util::error::lucene_error::Result<()> {
      self.$field.end()
    }

    fn set_reader(
      &mut self,
      input: $crate::core::analysis::reader::ReaderEnum,
    ) -> $crate::core::util::error::lucene_error::Result<()> {
      self.$field.input_mut().set_reader(input)
    }

    fn get_attribute_source(&self) -> &Self::Attrs {
      self.$field.input().get_attribute_source()
    }

    fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
      self.$field.input_mut().get_attribute_source_mut()
    }
  };
}
pub(crate) use delegate_filtering_token_filter;
