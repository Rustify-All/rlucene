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
use super::fragmenter::Fragmenter;
use super::query_scorer::{QueryScorer, QueryScorerBase};
use crate::core::analysis::token_stream::{TokenStream, TokenStreamAttributes};
use crate::core::index::index_reader::IndexReader;
use crate::core::util::attribute_source::AttributeKey;
use crate::core::util::error::lucene_error::Result;

const DEFAULT_FRAGMENT_SIZE: i32 = 100;

/// An example [`Fragmenter`] that breaks text into equal-sized fragments without splitting
/// matching spans.
///
/// The highlighter owns the [`QueryScorer`] and lends the same scorer
/// to the fragmenter for each fragment check.
pub struct SimpleSpanFragmenter {
  fragment_size: i32,
  current_num_frags: i32,
  position: i32,
  wait_for_pos: i32,
  text_size: i32,
}

impl SimpleSpanFragmenter {
  pub fn new() -> Self {
    Self::with_fragment_size(DEFAULT_FRAGMENT_SIZE)
  }

  /// Sets the size of each fragment in characters.
  pub fn with_fragment_size(fragment_size: i32) -> Self {
    Self {
      fragment_size,
      current_num_frags: 0,
      position: -1,
      wait_for_pos: -1,
      text_size: 0,
    }
  }

  /// Checks the current token with the same `query_scorer` that scored the hits.
  /// See [`Fragmenter::is_new_fragment`].
  pub fn is_new_fragment<A: TokenStreamAttributes + ?Sized, R: IndexReader, H: QueryScorerBase>(
    &mut self,
    attributes: &A,
    query_scorer: &QueryScorer<R, H>,
  ) -> Result<bool> {
    self.position = self
      .position
      .wrapping_add(attributes.get_position_increment()?);

    if self.wait_for_pos <= self.position {
      self.wait_for_pos = -1;
    } else if self.wait_for_pos != -1 {
      return Ok(false);
    }

    let (length, buffer) = attributes.char_term_buffer()?;
    let term: String = buffer[..length].iter().collect();
    let w_span_term = query_scorer.get_weighted_span_term(&term)?;

    if let Some(w_span_term) = w_span_term {
      let position_spans = w_span_term.get_position_spans();

      for position_span in position_spans {
        if position_span.start == self.position {
          self.wait_for_pos = position_span.end.wrapping_add(1);
          break;
        }
      }
    }

    let is_new_frag = attributes.end_offset()?
      >= self.fragment_size.wrapping_mul(self.current_num_frags)
      && self.text_size.wrapping_sub(attributes.end_offset()?)
        >= ((self.fragment_size as u32) >> 1) as i32;

    if is_new_frag {
      self.current_num_frags = self.current_num_frags.wrapping_add(1);
    }

    Ok(is_new_frag)
  }

  /// Initializes the fragmenter for the supplied text and stream. See [`Fragmenter::start`].
  pub fn start<TS: TokenStream + ?Sized>(&mut self, original_text: &str, token_stream: &mut TS) {
    self.position = -1;
    self.current_num_frags = 1;
    self.text_size = original_text.encode_utf16().count() as i32;
    let attributes = token_stream.get_attribute_source_mut();
    attributes.ensure_packed_token_attributes(&[AttributeKey::CharTerm]);
    attributes.ensure_packed_token_attributes(&[AttributeKey::PositionIncrement]);
    attributes.ensure_packed_token_attributes(&[AttributeKey::Offset]);
  }
}

impl<R: IndexReader, H: QueryScorerBase> Fragmenter<QueryScorer<R, H>> for SimpleSpanFragmenter {
  fn is_new_fragment<A: TokenStreamAttributes + ?Sized>(
    &mut self,
    attributes: &A,
    query_scorer: &QueryScorer<R, H>,
  ) -> Result<bool> {
    self.is_new_fragment(attributes, query_scorer)
  }

  fn start<TS: TokenStream + ?Sized>(&mut self, original_text: &str, token_stream: &mut TS) {
    self.start(original_text, token_stream);
  }
}

impl Default for SimpleSpanFragmenter {
  fn default() -> Self {
    Self::new()
  }
}
