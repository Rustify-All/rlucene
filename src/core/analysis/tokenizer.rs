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
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes, TokenStreamBase};
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
/// A [`Tokenizer`] is a [`TokenStream`] whose input is a [`ReaderEnum`].
///
/// Implement [`TokenStream::increment_token`] and clear the attributes before
/// setting the values for each token.
pub trait Tokenizer: TokenStream {
  fn get_tokenizer_base_mut(&mut self) -> &mut TokenizerBase<Self::Attrs>;
  fn get_tokenizer_base(&self) -> &TokenizerBase<Self::Attrs>;
  /// Corrects `current_off` through the input character filters, if any.
  ///
  /// Delegates to [`ReaderEnum::correct_offset`], which returns `current_off`
  /// unchanged for an unfiltered reader.
  /// Maps an offset seen in the output back to the original input.
  fn correct_offset(&self, current_off: i32) -> i32 {
    let base = self.get_tokenizer_base();
    base.input.correct_offset(current_off)
  }
}

pub struct TokenizerBase<A: TokenStreamAttributes = Attributes> {
  /// The text source for this Tokenizer.
  pub(crate) input: ReaderEnum,
  /// Reader that becomes the active input on [`TokenStream::reset`].
  pub(crate) input_pending: ReaderEnum,
  pub(crate) token_stream_base: TokenStreamBase<A>,
}
impl<A: TokenStreamAttributes> TokenizerBase<A> {
  /// Constructs a tokenizer base with the supplied attributes and no input.
  /// Supply a reader through [`TokenStream::set_reader`] before resetting it.
  pub fn new(att: A) -> Self {
    Self {
      input_pending: ReaderEnum::IllegalState(IllegalStateReader),
      input: ReaderEnum::IllegalState(IllegalStateReader),
      token_stream_base: TokenStreamBase::new(att),
    }
  }
}

impl<A: TokenStreamAttributes> Drop for TokenizerBase<A> {
  fn drop(&mut self) {
    let _ = self.close();
  }
}

impl<A: TokenStreamAttributes> Closeable for TokenizerBase<A> {
  /// Releases resources associated with this stream.
  /// Tokenizer implementations must also call this method to close the input reader.
  fn close(&mut self) -> Result<()> {
    self.input.close()?;
    // LUCENE-2387. Release both readers after close so their storage can be reclaimed.
    self.input = ReaderEnum::IllegalState(IllegalStateReader);
    self.input_pending = ReaderEnum::IllegalState(IllegalStateReader);
    Ok(())
  }
}

impl<A: TokenStreamAttributes> TokenStream for TokenizerBase<A> {
  type Attrs = A;

  fn end(&mut self) -> Result<()> {
    self.default_end()
  }

  fn reset(&mut self) -> Result<()> {
    self.default_reset()?;
    self.input = std::mem::take(&mut self.input_pending);
    self.input_pending = ReaderEnum::IllegalState(IllegalStateReader);
    Ok(())
  }

  fn get_attribute_source(&self) -> &A {
    &self.token_stream_base.att
  }

  fn get_attribute_source_mut(&mut self) -> &mut A {
    &mut self.token_stream_base.att
  }

  /// Stages a new reader for the next reset. An analyzer typically uses this
  /// to reuse a tokenizer after its previous input has been closed.
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    if !matches!(self.input, ReaderEnum::IllegalState(_)) {
      return Err(LuceneError::illegal_state(
        "TokenStream contract violation: close() call missing",
      ));
    }
    self.input_pending = input;
    Ok(())
  }
}
#[derive(Debug, Clone, Default)]
pub struct IllegalStateReader;
impl Reader for IllegalStateReader {
  fn read_range(&mut self, _buf: &mut [char], _off: usize, _len: usize) -> Result<i32> {
    Err(LuceneError::illegal_state(
      "TokenStream contract violation: reset()/close() call missing, \
reset() called multiple times, or the Tokenizer implementation does not delegate reset() to TokenizerBase. \
Please see the TokenStream trait documentation for the correct consuming workflow.",
    ))
  }

  fn close(&mut self) -> Result<()> {
    Ok(())
  }
}
