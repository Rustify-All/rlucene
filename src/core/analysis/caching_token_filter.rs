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
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::{Attributes, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};

/// Caches the input's token attribute states for repeated consumption.
/// The first call to [`TokenStream::increment_token`] fills the cache.
/// A failed fill requires a successful reset before retrying.
///
/// Before the first fill, [`TokenStream::reset`] propagates to the input.
/// Once cached, resets rewind the local list of token states. Before Lucene 5,
/// resets never propagated to the input.
pub struct CachingTokenFilter<T> {
  base: TokenFilterBase<T>,
  cache: Option<CachedStates>,
  needs_reset: bool,
}

struct CachedStates {
  states: Vec<Option<State>>,
  next: usize,
  final_state: Option<State>,
}

impl<T> CachingTokenFilter<T> {
  /// Wraps an input token stream. Reset the filter before consuming it.
  /// Do not reset the input separately. This filter performs that step.
  pub fn new(input: T) -> Self {
    Self {
      base: TokenFilterBase::new(input),
      cache: None,
      needs_reset: false,
    }
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenStream for CachingTokenFilter<T> {
  type Attrs = Attributes;

  fn is_caching_token_filter(&self) -> bool {
    true
  }

  /// Resets the input before caching, or rewinds an existing cache.
  fn reset(&mut self) -> Result<()> {
    if let Some(cache) = &mut self.cache {
      cache.next = 0;
    } else {
      // Before the first fill, reset the input itself.
      self.needs_reset = true;
      self.base.reset()?;
      self.needs_reset = false;
    }
    Ok(())
  }

  /// Reads and caches all tokens on the first call, then replays their states.
  fn increment_token(&mut self) -> Result<bool> {
    if self.needs_reset {
      return Err(LuceneError::illegal_state(
        "reset the token stream before filling the cache again",
      ));
    }

    let cache = match self.cache {
      Some(ref mut cache) => cache,
      None => {
        // Fill the cache lazily on the first advance.
        // A failed fill may consume part of the input. Reset before retrying.
        self.needs_reset = true;
        let cache = Self::fill_cache(&mut self.base)?;
        self.needs_reset = false;
        self.cache.insert(cache)
      },
    };
    let Some(state) = cache.states.get(cache.next) else {
      // The cache is exhausted.
      return Ok(false);
    };
    // Keep the cached tokens immutable so a reset can replay them.
    self
      .base
      .get_attribute_source_mut()
      .restore_state(state.as_ref())?;
    cache.next += 1;
    Ok(true)
  }

  /// Restores the state captured after the input's `end` call.
  fn end(&mut self) -> Result<()> {
    if let Some(cache) = &self.cache {
      self
        .base
        .get_attribute_source_mut()
        .restore_state(cache.final_state.as_ref())?;
    }
    Ok(())
  }

  /// Installs a new reader and discards the cache on success.
  /// Reset the filter before consuming the new reader.
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)?;
    self.cache = None;
    self.needs_reset = true;
    Ok(())
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}

impl<T: TokenStream<Attrs = Attributes>> CachingTokenFilter<T> {
  fn fill_cache(base: &mut TokenFilterBase<T>) -> Result<CachedStates> {
    let mut states = Vec::new();
    while base.input.increment_token()? {
      states.push(base.get_attribute_source().capture_state()?);
    }
    // Capture the final state after end-of-stream processing.
    base.end()?;
    let final_state = base.get_attribute_source().capture_state()?;
    Ok(CachedStates {
      states,
      next: 0,
      final_state,
    })
  }

  /// Returns whether the underlying token stream has been consumed and cached.
  pub fn is_cached(&self) -> bool {
    self.cache.is_some()
  }
}

impl<T: TokenStream<Attrs = Attributes>> Closeable for CachingTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}

impl<T: TokenStream<Attrs = Attributes>> TokenFilter for CachingTokenFilter<T> {}
