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
use super::super::synonym_graph_filter::TYPE_SYNONYM;
use super::term_and_boost::TermAndBoost;
use super::word2vec_synonym_provider::Word2VecSynonymProvider;
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_filter::{TokenFilter, TokenFilterBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, State};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use std::sync::Arc;

/// Emits each input token first, followed by its single-token Word2Vec synonyms. Each synonym
/// keeps the original offsets, has type `SYNONYM` and spans one position with increment zero.
/// Terms absent from the model pass through unchanged.
///
/// Similarity controls which neighbors are emitted. The filter preserves the input boost when
/// restoring the original attributes.
pub struct Word2VecSynonymFilter<T> {
  base: TokenFilterBase<T>,
  synonym_provider: Arc<Word2VecSynonymProvider>,
  max_synonyms_per_term: usize,
  min_accepted_similarity: f32,
  synonym_buffer: std::vec::IntoIter<TermAndBoost>,
  last_state: Option<State>,
  bytes_ref_builder: BytesRefBuilder<Vec<u8>>,
}

impl<T: TokenStream> Word2VecSynonymFilter<T> {
  /// Shares a provider across streams. The count and minimum similarity are passed to each
  /// lookup. A score equal to the minimum qualifies.
  pub fn new(
    mut input: T,
    synonym_provider: Arc<Word2VecSynonymProvider>,
    max_synonyms_per_term: usize,
    min_accepted_similarity: f32,
  ) -> Self {
    input
      .get_attribute_source_mut()
      .ensure_packed_token_attributes(&[
        AttributeKey::CharTerm,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
        AttributeKey::Type,
      ]);
    Self {
      base: TokenFilterBase::new(input),
      synonym_provider,
      max_synonyms_per_term,
      min_accepted_similarity,
      synonym_buffer: Vec::new().into_iter(),
      last_state: None,
      bytes_ref_builder: BytesRefBuilder::new(),
    }
  }
}

impl<T: TokenStream> TokenStream for Word2VecSynonymFilter<T> {
  type Attrs = T::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    // Drain this group before reading another term. Start each alternative from the original
    // state so an earlier synonym cannot change the next one.
    if let Some(synonym) = self.synonym_buffer.next() {
      let att = self.base.get_attribute_source_mut();
      att.clear_attributes()?;
      att.restore_state(self.last_state.as_ref())?;
      att.set_empty()?;
      att.append_str(Some(std::str::from_utf8(synonym.term.as_byte_slice())?))?;
      att.set_type(TYPE_SYNONYM)?;
      att.set_position_length(1)?;
      att.set_position_increment(0)?;
      return Ok(true);
    }
    if self.base.input.increment_token()? {
      let att = self.base.get_attribute_source();
      let buffer = att.buffer()?;
      let length = att.length()?;
      self
        .bytes_ref_builder
        .copy_chars_from_chars(buffer, 0, length)?;
      let term = self.bytes_ref_builder.get_bytes_ref();
      let synonyms = self.synonym_provider.get_synonyms(
        term,
        self.max_synonyms_per_term,
        self.min_accepted_similarity,
      )?;
      // Only a term with neighbors needs a saved state. Return the original now and emit the
      // queued synonyms on later calls.
      if !synonyms.is_empty() {
        self.last_state = att.capture_state()?;
        self.synonym_buffer = synonyms.into_iter();
      }
      return Ok(true);
    }
    Ok(false)
  }

  fn end(&mut self) -> Result<()> {
    self.base.end()
  }

  fn reset(&mut self) -> Result<()> {
    self.base.reset()?;
    self.synonym_buffer = Vec::new().into_iter();
    self.last_state = None;
    Ok(())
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

impl<T: TokenStream> TokenFilter for Word2VecSynonymFilter<T> {}
impl<T: TokenStream> Closeable for Word2VecSynonymFilter<T> {
  fn close(&mut self) -> Result<()> {
    self.base.close()
  }
}
