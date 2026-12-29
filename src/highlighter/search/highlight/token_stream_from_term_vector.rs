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
use crate::core::index::BytesRefValue;
use crate::core::index::postings_enum::{OFFSETS, PAYLOADS, POSITIONS, PostingsEnum};
use crate::core::index::terms::Terms;
use crate::core::index::terms_enum::TermsEnum;
use crate::core::search::doc_id_set_iterator::DocIdSetIterator;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::bytes_ref_array::BytesRefArray;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::Closeable;
use crate::core::util::counter::new_counter;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::sortable_bytes_ref_array::SortableBytesRefArray;
use std::cmp::Ordering;
use std::sync::Arc;

/// A [`TokenStream`] created from a term vector field with positions or offsets, or both.
/// Register [`AttributeKey::Payload`] before the first call to
/// [`increment_token`](TokenStream::increment_token) if payloads are wanted.
/// Having payloads in the vector does not register the attribute. The first call
/// checks whether the consumer requested it and skips loading payloads otherwise.
/// [`reset`](TokenStream::reset) is efficient and requires no caching wrapper.
///
/// The implementation indexes tokens by position. It assumes there are no massive gaps
/// and few tokens per position, since inserting into each sorted linked list takes
/// O(N²) time in total. Without positions, start offsets divided by eight temporarily
/// stand in for positions. Tokens with equal start offsets share a final position,
/// and tokens at different offsets are adjacent.
///
/// # Internal
/// This API is for internal use.
pub struct TokenStreamFromTermVector<T> {
  vector: Arc<T>,
  // Offset and payload attributes are optional.
  attributes: Attributes,
  max_start_offset: i32,
  has_offsets: bool,
  // Shared storage for term text.
  term_chars_builder: Vec<char>,
  // Only used when the payload attribute is present.
  payloads_bytes_ref_array: Option<BytesRefArray>,
  // Links are indices into the token array, with -1 denoting the end of a list.
  tokens: Vec<TokenLL>,
  first_token: i32, // Head of the linked list.
  increment_token: i32,
  initialized: bool, // Initialized lazily.
}

impl<T: Terms> TokenStreamFromTermVector<T> {
  /// Creates a stream from `vector`, which must supply positions, offsets or both.
  /// Un-inversion is delayed until the first call to [`increment_token`](TokenStream::increment_token).
  /// Tokens starting beyond `max_start_offset` are excluded. Use `-1` for no limit.
  pub fn new(vector: T, max_start_offset: i32) -> Result<Self> {
    let max_start_offset = if max_start_offset < 0 {
      i32::MAX
    } else {
      max_start_offset
    };
    if !vector.has_positions() && !vector.has_offsets() {
      return Err(LuceneError::illegal_argument(
        "The term vector needs positions and/or offsets.",
      ));
    }
    debug_assert!(vector.has_freqs());
    let mut attributes = Attributes::new();
    // The test framework's default packed token also binds Payload. Here the
    // consumer must be able to request it independently.
    attributes.ensure_packed_interfaces(
      &[AttributeKey::CharTerm, AttributeKey::PositionIncrement],
      &[
        AttributeKey::Type,
        AttributeKey::PositionIncrement,
        AttributeKey::PositionLength,
        AttributeKey::Offset,
        AttributeKey::TermFrequency,
        AttributeKey::CharTerm,
        AttributeKey::TermToBytesRef,
      ],
    );
    debug_assert!(!attributes.has_attribute(AttributeKey::Payload));
    Ok(Self {
      vector: Arc::new(vector),
      attributes,
      max_start_offset,
      has_offsets: false,
      term_chars_builder: Vec::new(),
      payloads_bytes_ref_array: None,
      tokens: Vec::new(),
      first_token: -1,
      increment_token: -1,
      initialized: false,
    })
  }

  pub fn get_term_vector_terms(&self) -> &T {
    &self.vector
  }

  pub(super) fn share_term_vector_terms(&self) -> Arc<T> {
    Arc::clone(&self.vector)
  }

  // The TokenStream implementation below handles reset.
  // Delay initialization so we can see which attributes the consumer wants,
  // particularly payloads.
  fn init(&mut self) -> Result<()> {
    debug_assert!(!self.initialized);
    let mut dp_enum_flags = POSITIONS;
    self.has_offsets = self.vector.has_offsets();
    if self.has_offsets {
      dp_enum_flags |= OFFSETS;
    }
    if self.vector.has_payloads() && self.attributes.has_attribute(AttributeKey::Payload) {
      dp_enum_flags |= OFFSETS | PAYLOADS; // Must ask for offsets too.
      self.payloads_bytes_ref_array = Some(BytesRefArray::new(new_counter(true).into())?);
    }

    // Store term data here. Seven is an overestimate of the average term length.
    self.term_chars_builder = Vec::with_capacity(self.vector.size()?.max(0) as usize * 7);

    // Step 1. Iterate over the terms, placing each token in an array by position.
    let mut positioned_tokens = self.init_tokens_array()?;
    let mut last_position = -1;
    let mut terms_enum = self.vector.iterator()?;
    let mut dp_enum = None;
    // let mut sum_freq = 0;
    loop {
      let Some(term_bytes_ref) = terms_enum.next()? else {
        break;
      };
      // Decode UTF-8 directly into the shared character buffer, avoiding the temporary
      // UTF-16 conversion buffer and the String that utf8_to_string would allocate.
      // If term vectors supported seeking by ordinal, we could keep just the ordinal
      // and look up the term on demand.
      let term_chars_off = self.term_chars_builder.len();
      self
        .term_chars_builder
        .extend(std::str::from_utf8(term_bytes_ref.as_bytes())?.chars());
      let term_chars_len = self.term_chars_builder.len() - term_chars_off;
      drop(term_bytes_ref);
      let mut postings = terms_enum.postings_with_flags(dp_enum, i32::from(dp_enum_flags))?;
      // TokenSources is expected to have checked the available vector features.
      postings.next_doc()?;
      let freq = postings.freq()?;
      // Emit one token per occurrence of the term.
      for _ in 0..freq {
        let mut pos = postings.next_position()?;
        let mut token = TokenLL {
          term_chars_off,
          term_chars_len: term_chars_len.min(i16::MAX as usize) as i16,
          position_increment: 0,
          start_offset: 0,
          end_offset_inc: 0,
          payload_index: -1,
          next: -1,
        };
        if self.has_offsets {
          token.start_offset = postings.start_offset()?;
          if token.start_offset > self.max_start_offset {
            continue; // Filter out tokens beyond the threshold.
          }
          token.end_offset_inc =
            (postings.end_offset()? - token.start_offset).min(i32::from(i16::MAX)) as i16;
          if pos == -1 {
            pos = token.start_offset >> 3; // Divide by eight.
          }
        }
        if let Some(payloads) = &mut self.payloads_bytes_ref_array
          && let Some(payload) = postings.get_payload()?
        {
          token.payload_index = payloads.append(&payload.as_bytes_ref())? as i32;
        }

        if pos < 0 {
          return Err(LuceneError::illegal_state(
            "Missing token position and offset",
          ));
        }
        // Add the token to the array indexed by position. Grow by less than 2x
        // since the original estimate should be close.
        if positioned_tokens.len() <= pos as usize {
          positioned_tokens.resize((pos as usize + 1) * 3 / 2, -1);
        }
        let head = &mut positioned_tokens[pos as usize];
        *head = token.insert_into_sorted_linked_list(&mut self.tokens, *head);
        last_position = last_position.max(pos);
      }
      dp_enum = Some(postings);
    }

    // To check the position estimate, log sum_freq, vector.size(), sum_freq / size,
    // last_position, last_position / sum_freq and the allocation ratio
    // original_position_estimate / (last_position + 1.0).

    // Step 2. Link the tokens and set position increments as we go.
    let mut prev_token_pos = -1;
    let mut prev_token = -1;
    let has_positions = self.vector.has_positions();
    for (pos, mut token) in positioned_tokens
      .into_iter()
      .take((last_position + 1) as usize)
      .enumerate()
    {
      if token == -1 {
        continue;
      }
      // Link the list for this position to the preceding list.
      if prev_token != -1 {
        debug_assert_eq!(self.tokens[prev_token as usize].next, -1);
        self.tokens[prev_token as usize].next = token;
      } else {
        debug_assert_eq!(self.first_token, -1);
        self.first_token = token;
      }
      // Set position increments.
      if has_positions {
        self.tokens[token as usize].position_increment = pos as i32 - prev_token_pos;
        while self.tokens[token as usize].next != -1 {
          token = self.tokens[token as usize].next;
          self.tokens[token as usize].position_increment = 0;
        }
      } else {
        self.tokens[token as usize].position_increment = 1;
        while self.tokens[token as usize].next != -1 {
          prev_token = token;
          token = self.tokens[token as usize].next;
          self.tokens[token as usize].position_increment = i32::from(
            self.tokens[prev_token as usize].start_offset
              != self.tokens[token as usize].start_offset,
          );
        }
      }
      prev_token_pos = pos as i32;
      prev_token = token;
    }
    self.initialized = true;
    Ok(())
  }

  fn init_tokens_array(&self) -> Result<Vec<i32>> {
    // Estimate the number of position slots from term stats. These factors
    // from Wikipedia reduce the likelihood of needing to grow the array.
    let sum_total_term_freq = self.vector.get_sum_total_term_freq()?;
    debug_assert_ne!(sum_total_term_freq, -1);
    // Fewer than one in ten documents exceed this estimate.
    let original_position_estimate = (sum_total_term_freq as f64 * 1.5) as usize;
    // Err on the side of a larger estimate based on the offset limit.
    let offset_limit_position_estimate = self.max_start_offset as usize / 5;
    // Use the smaller estimate, but no fewer than 64 slots.
    Ok(vec![
      -1;
      original_position_estimate
        .min(offset_limit_position_estimate)
        .max(64)
    ])
  }
}

impl<T: Terms> TokenStream for TokenStreamFromTermVector<T> {
  type Attrs = Attributes;

  fn reset(&mut self) -> Result<()> {
    self.increment_token = -1;
    self.default_reset()
  }

  fn increment_token(&mut self) -> Result<bool> {
    if self.increment_token == -1 {
      if !self.initialized {
        self.init()?;
        debug_assert!(self.initialized);
      }
      self.increment_token = self.first_token;
      if self.increment_token == -1 {
        return Ok(false);
      }
    } else {
      let next = self.tokens[self.increment_token as usize].next;
      if next == -1 {
        return Ok(false);
      }
      self.increment_token = next;
    }

    let token = &self.tokens[self.increment_token as usize];
    self.attributes.clear_attributes()?;
    self.attributes.copy_buffer(
      &self.term_chars_builder,
      token.term_chars_off,
      token.term_chars_len as usize,
    )?;
    self
      .attributes
      .set_position_increment(token.position_increment)?;
    if self.has_offsets {
      self.attributes.set_offset(
        token.start_offset,
        token.start_offset + i32::from(token.end_offset_inc),
      )?;
    }
    // Only fetch the payload bytes when the consumer requested the attribute.
    if let Some(payloads) = &self.payloads_bytes_ref_array {
      self.attributes.set_payload(if token.payload_index == -1 {
        None
      } else {
        Some(payloads.get(token.payload_index as usize)?.into_owned())
      })?;
    }
    Ok(true)
  }

  fn end(&mut self) -> Result<()> {
    self.default_end()
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    &self.attributes
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    &mut self.attributes
  }
}

impl<T> Closeable for TokenStreamFromTermVector<T> {}

// The Vec stores these entries inline. An index links each token to the next.
// The memory per token is the size of TokenLL, including any alignment padding.
struct TokenLL {
  term_chars_off: usize, // Index in term_chars_builder.
  term_chars_len: i16,
  position_increment: i32,
  start_offset: i32,
  end_offset_inc: i16, // Add to start_offset to get the end offset.
  payload_index: i32,
  next: i32,
}

impl TokenLL {
  /// Inserts the token in sorted order into the list starting at `head` (`-1` for
  /// an empty list). Returns the new head, which is this token if it sorts first.
  /// Inserting N tokens costs O(N²), but N should be a handful at most.
  fn insert_into_sorted_linked_list(mut self, tokens: &mut Vec<Self>, head: i32) -> i32 {
    debug_assert_eq!(self.next, -1);
    let index = tokens.len() as i32;
    if head == -1 || self.compare_offsets(&tokens[head as usize]) != Ordering::Greater {
      self.next = head;
      tokens.push(self);
      return index;
    }
    let mut prev = head;
    while tokens[prev as usize].next != -1
      && self.compare_offsets(&tokens[tokens[prev as usize].next as usize]) == Ordering::Greater
    {
      prev = tokens[prev as usize].next;
    }
    self.next = tokens[prev as usize].next;
    tokens[prev as usize].next = index;
    tokens.push(self);
    head
  }

  /// By start offset, then end offset.
  fn compare_offsets(&self, token_b: &Self) -> Ordering {
    self
      .start_offset
      .cmp(&token_b.start_offset)
      .then_with(|| self.end_offset_inc.cmp(&token_b.end_offset_inc))
  }
}
