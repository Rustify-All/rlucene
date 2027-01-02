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
use crate::core::util::attribute_source::State;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Caches each token passing through the main stream for replay by one or
/// more sinks. Consume the source before resetting and reading a sink.
pub struct TeeSinkTokenFilter<T> {
  base: TokenFilterBase<T>,
  pending: Vec<Option<State>>,
  cached_states: Arc<States>,
}
impl<T: TokenStream> TeeSinkTokenFilter<T> {
  pub fn new(input: T) -> Self {
    Self {
      base: TokenFilterBase::new(input),
      pending: Vec::new(),
      cached_states: Arc::default(),
    }
  }
  pub fn new_sink_token_stream(&self) -> Result<SinkTokenStream<T::Attrs>> {
    Ok(SinkTokenStream::new(
      self.base.get_attribute_source().clone_attributes()?,
      Arc::clone(&self.cached_states),
    ))
  }
  pub fn consume_all_tokens(&mut self) -> Result<()> {
    while self.increment_token()? {}
    Ok(())
  }
}
impl<T: TokenStream> TokenStream for TeeSinkTokenFilter<T> {
  type Attrs = T::Attrs;
  fn increment_token(&mut self) -> Result<bool> {
    if self.base.input.increment_token()? {
      let state = self.base.get_attribute_source().capture_state()?;
      self.pending.push(state);
      return Ok(true);
    }
    // consume_all_tokens makes the tokens available without calling end.
    self.cached_states.publish(&mut self.pending);
    Ok(false)
  }
  fn end(&mut self) -> Result<()> {
    // A downstream filter can stop before it reaches the input's EOF.
    self.cached_states.publish(&mut self.pending);
    self.base.end()?;
    let state = self.base.get_attribute_source().capture_state()?;
    self.cached_states.set_final_state(state);
    Ok(())
  }
  fn reset(&mut self) -> Result<()> {
    self.cached_states.reset(&mut self.pending);
    self.base.reset()
  }
  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.base.set_reader(input)
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    self.base.get_attribute_source()
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.base.get_attribute_source_mut()
  }
}
impl<T: TokenStream> TokenFilter for TeeSinkTokenFilter<T> {}
impl<T: TokenStream> Closeable for TeeSinkTokenFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.cached_states.publish(&mut self.pending);
    self.base.close()
  }
}

/// A replay cursor with independent attributes over the cached source states.
pub struct SinkTokenStream<A> {
  source: A,
  cached_states: Arc<States>,
  snapshot: Option<Arc<Vec<Option<State>>>>,
  cursor: usize,
  generation: Option<usize>,
}
impl<A: TokenStreamAttributes> SinkTokenStream<A> {
  fn new(source: A, cached_states: Arc<States>) -> Self {
    Self {
      source,
      cached_states,
      snapshot: None,
      cursor: 0,
      generation: None,
    }
  }
}
impl<A: TokenStreamAttributes> TokenStream for SinkTokenStream<A> {
  type Attrs = A;
  fn increment_token(&mut self) -> Result<bool> {
    let generation = self
      .generation
      .ok_or_else(|| LuceneError::illegal_state("SinkTokenStream must be reset before use"))?;
    if generation != self.cached_states.generation.load(Ordering::Acquire) {
      self.snapshot = None;
      return self.cached_states.invalidated_cursor(self.cursor);
    }
    let Some(state) = self
      .snapshot
      .as_ref()
      .and_then(|states| states.get(self.cursor))
    else {
      self.snapshot = None;
      return Ok(false);
    };
    self.cursor += 1;
    self.source.restore_state(state.as_ref())?;
    Ok(true)
  }
  fn end(&mut self) -> Result<()> {
    // The source can finish its end processing after this sink's reset.
    let cached = self.cached_states.published.lock();
    if let Some(state) = cached.final_state.as_ref() {
      self.source.restore_state(Some(state))?;
    }
    Ok(())
  }
  fn reset(&mut self) -> Result<()> {
    let cached = self.cached_states.published.lock();
    self.snapshot = cached.tokens.clone();
    self.cursor = 0;
    self.generation = Some(self.cached_states.generation.load(Ordering::Relaxed));
    Ok(())
  }
  fn get_attribute_source(&self) -> &Self::Attrs {
    &self.source
  }
  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    &mut self.source
  }
}
impl<A> Closeable for SinkTokenStream<A> {}

#[derive(Default)]
struct States {
  published: Mutex<Published>,
  generation: AtomicUsize,
}

#[derive(Default)]
struct Published {
  tokens: Option<Arc<Vec<Option<State>>>>,
  final_state: Option<State>,
}
impl States {
  fn publish(&self, pending: &mut Vec<Option<State>>) {
    if !pending.is_empty() {
      let mut published = self.published.lock();
      published.tokens = Some(Arc::new(std::mem::take(pending)));
      self.generation.fetch_add(1, Ordering::Release);
    }
  }
  fn set_final_state(&self, state: Option<State>) {
    self.published.lock().final_state = state;
  }
  fn invalidated_cursor(&self, cursor: usize) -> Result<bool> {
    // ArrayList.hasNext checks the current size before next checks for modification.
    let published = self.published.lock();
    if cursor == published.tokens.as_ref().map_or(0, |tokens| tokens.len()) {
      return Ok(false);
    }
    Err(LuceneError::concurrent_modification(
      "cached token states changed during iteration",
    ))
  }
  fn reset(&self, pending: &mut Vec<Option<State>>) {
    let mut published = self.published.lock();
    published.final_state = None;
    let tokens = published.tokens.take();
    self.generation.fetch_add(1, Ordering::Release);
    drop(published);
    // Reuse the buffer only when no sink is still holding its snapshot.
    if let Some(tokens) = tokens.and_then(Arc::into_inner) {
      *pending = tokens;
    }
    pending.clear();
  }
}
