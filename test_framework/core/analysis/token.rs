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
use crate::core::analysis::token_attributes::char_term_attribute::CharTermAttribute;
use crate::core::analysis::token_attributes::char_term_attribute_impl::CharTermAttributeImpl;
use crate::core::analysis::token_attributes::flags_attribute::FlagsAttribute;
use crate::core::analysis::token_attributes::offset_attribute::OffsetAttribute;
use crate::core::analysis::token_attributes::packed_token_attribute_impl::PackedTokenAttributeImpl;
use crate::core::analysis::token_attributes::payload_attribute::PayloadAttribute;
use crate::core::analysis::token_attributes::position_increment_attribute::PositionIncrementAttribute;
use crate::core::analysis::token_attributes::position_length_attribute::PositionLengthAttribute;
use crate::core::index::BytesRef;
use crate::core::util::attribute::Attribute;
use crate::core::util::attribute_impl::AttributeImpl;
use crate::core::util::error::lucene_error::Result;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
/// A token is an occurrence of a term from the text of a field. It consists of the term text, the
/// start and end offset of the term in the text of the field, and a type string.
///
/// Offsets let applications associate tokens with source text for highlighting
/// query terms or showing matching fragments in a
/// [keyword in context](https://en.wikipedia.org/wiki/Key_Word_in_Context) display.
/// The tokenizer assigns a lexical or syntactic type, such as `"eos"` for an
/// end-of-sentence marker. The default is `"word"`. An optional variable-length
/// byte payload can be read from the index with `PostingsEnum::get_payload`.
///
/// - Since the change from Lucene 2.4, clearing a token restores all defaults.
/// - In a chain of streams, the current type may no longer describe the term.
/// - Keep offsets tied to the original text when making adjustments.
/// - Clone a reusable token before caching it. Clone it again before injecting
///   the cached value into a stream that may be reset.
///
/// The test configuration embeds [`TokenBase`] in the packed token and
/// registers the basic attribute keys on that shared value. Other attributes
/// can have separate implementations.
pub type Token = CharTermAttributeImpl<PackedTokenAttributeImpl>;
#[derive(Clone)]
pub struct TokenBase {
  flags: i32,
  payload: Option<BytesRef<Vec<u8>>>,
  attribute: HashSet<String>,
}
/// Constructs a [`Token`] without term text.
pub fn new() -> Result<CharTermAttributeImpl<PackedTokenAttributeImpl>> {
  PackedTokenAttributeImpl::new()
}
/// Constructs a [`Token`] with the given term text and offsets. The type defaults to `"word"`.
///
/// `start` and `end` are offsets in the source text. For faster indexing, write the term text
/// through [`CharTermAttribute::buffer_mut`] and record its length with
/// [`CharTermAttribute::set_length`].
pub fn with_range(
  text: Option<&str>,
  start: i32,
  end: i32,
) -> Result<CharTermAttributeImpl<PackedTokenAttributeImpl>> {
  let mut base = PackedTokenAttributeImpl::new()?;
  base.append_str(text)?;
  base.sub.set_offset(start, end)?;
  Ok(base)
}
/// Constructs a [`Token`] with the given term text, position increment, and offsets.
pub fn with_pos_inc(
  text: &str,
  pos_inc: i32,
  start: i32,
  end: i32,
) -> Result<CharTermAttributeImpl<PackedTokenAttributeImpl>> {
  let mut base = PackedTokenAttributeImpl::new()?;
  base.append_str(Some(text))?;
  base.sub.set_offset(start, end)?;
  base.sub.set_position_increment(pos_inc)?;
  Ok(base)
}

/// Constructs a token with explicit text, source offsets, position increment
/// and position length. The length specifies how many positions the token spans.
pub fn with_all(
  text: &str,
  pos_inc: i32,
  start: i32,
  end: i32,
  pos_length: i32,
) -> Result<CharTermAttributeImpl<PackedTokenAttributeImpl>> {
  let mut base = PackedTokenAttributeImpl::new()?;
  base.append_str(Some(text))?;
  base.sub.set_offset(start, end)?;
  base.sub.set_position_increment(pos_inc)?;
  base.sub.set_position_length(pos_length)?;
  Ok(base)
}
impl TokenBase {
  /// Returns the payload to a filter for reuse before the next token clears it.
  pub(crate) fn take_payload(&mut self) -> Option<BytesRef<Vec<u8>>> {
    self.payload.take()
  }
}

impl Default for TokenBase {
  fn default() -> Self {
    let mut v = TokenBase {
      flags: 0,
      payload: None,
      attribute: HashSet::new(),
    };
    v.attribute
      .insert(<TokenBase as FlagsAttribute>::ATTRIBUTE_NAME.to_string());
    v.attribute
      .insert(<TokenBase as PayloadAttribute>::ATTRIBUTE_NAME.to_string());
    v
  }
}

impl Attribute for TokenBase {
  fn get_attribute_name(&self) -> Result<&HashSet<String>> {
    Ok(&self.attribute)
  }
}

impl FlagsAttribute for TokenBase {
  /// Returns the bits set on this token. See [`FlagsAttribute`].
  fn get_flags(&self) -> i32 {
    self.flags
  }

  /// Replaces this token's flags. See [`FlagsAttribute`].
  fn set_flags(&mut self, flags: i32) {
    self.flags = flags;
  }
}
impl PayloadAttribute for TokenBase {
  /// Returns this token's optional payload. See [`PayloadAttribute`].
  fn get_payload(&self) -> Option<&BytesRef<Vec<u8>>> {
    self.payload.as_ref()
  }

  /// Sets this token's payload. See [`PayloadAttribute`].
  fn set_payload(&mut self, payload: Option<BytesRef<Vec<u8>>>) {
    self.payload = payload;
  }
}

impl AttributeImpl for TokenBase {
  /// Resets the flags and payload. The enclosing packed token resets the term
  /// text, position increment, position length, offsets and lexical type.
  fn clear(&mut self) {
    self.flags = 0;
    self.payload = None;
  }

  type AttributeImpl = Self;

  fn copy_to(&self, other: &mut Self::AttributeImpl) -> Result<()> {
    other.set_flags(self.flags);
    // Deep-copy the payload so the destination remains independent of the source.
    other.set_payload(
      self
        .payload
        .as_ref()
        .map(BytesRef::deep_copy_of)
        .transpose()?,
    );
    Ok(())
  }
}
impl PartialEq for TokenBase {
  fn eq(&self, other: &Self) -> bool {
    self.flags == other.flags && self.payload == other.payload
  }
}
impl Eq for TokenBase {}
impl Hash for TokenBase {
  fn hash<H: Hasher>(&self, state: &mut H) {
    self.flags.hash(state);
    self.payload.hash(state)
  }
}
