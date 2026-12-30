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
use crate::core::util::attribute::Attribute;
use crate::core::util::error::lucene_error::Result;
use std::fmt::Display;

/// The current token's term text, stored as Rust `char` values.
/// Lengths and indices count Unicode scalar values. Source offsets
/// from Lucene tokenizers count UTF-16 code units.
pub trait CharTermAttribute: Attribute + Display {
  #[cfg(any(test, debug_assertions))]
  const ATTRIBUTE_NAME: &'static str = NAME;

  fn length(&self) -> usize;
  /// Copies the contents of `buffer[offset..offset+length]` into the internal term buffer.
  ///
  /// # Parameters
  ///
  /// - `buffer`: the source character slice  
  /// - `offset`: index of first character to copy  
  /// - `length`: number of characters to copy  
  fn copy_buffer(&mut self, buffer: &[char], offset: usize, length: usize) -> Result<()>;

  /// Returns the internal term buffer which you can directly alter.
  ///
  /// If the buffer is too small for your token, use [`resize_buffer`](Self::resize_buffer) to grow it.
  /// After altering the buffer be sure to call [`set_length`](Self::set_length) to record the number
  /// of valid characters placed into it.
  ///
  /// **Note:** the returned slice may be larger than the valid length.
  fn buffer_mut(&mut self) -> &mut [char];
  /// Borrows the whole term buffer. Only the first [`Self::length`] characters
  /// belong to the term. To edit them, use [`Self::buffer_mut`] or grow the
  /// buffer with [`Self::resize_buffer`], then set the valid length with
  /// [`Self::set_length`].
  fn buffer(&self) -> &[char];

  /// Grows the term buffer to at least `new_size`, preserving existing content.
  ///
  /// # Returns
  ///
  /// A mutable slice to the new buffer (with `len() >= new_size`).
  fn resize_buffer(&mut self, new_size: usize) -> Result<&mut [char]>;

  /// Sets the number of valid characters (length of the term) in the term buffer.
  ///
  /// Use this to truncate the buffer or to synchronize with external buffer manipulation.
  /// To grow the buffer, call [`resize_buffer`](Self::resize_buffer) first.
  ///
  /// # Returns
  ///
  /// `self` for chaining.
  fn set_length(&mut self, length: usize) -> Result<&mut Self>;

  /// Resets the term buffer to zero length.
  ///
  /// Use before calling this attribute's append methods.
  ///
  /// # Returns
  ///
  /// `self` for chaining.
  fn set_empty(&mut self) -> &mut Self;

  // Like the in-memory append operations in Lucene, these require no I/O.
  /// Appends the subsequence at the Rust `char` indices `start..end`.
  /// These indices count Unicode scalar values, like [`Self::length`].
  /// If `csq` is `None`, the indices apply to the string `"null"`.
  ///
  /// # Returns
  ///
  /// `self` for chaining.
  fn append_range(&mut self, csq: Option<&str>, start: usize, end: usize) -> Result<&mut Self>;

  /// Appends a single character `c` to this term.
  ///
  /// # Returns
  ///
  /// `self` for chaining.
  fn append_char(&mut self, c: char) -> Result<&mut Self>;

  /// Appends the characters of a string or borrowed string buffer in order,
  /// increasing the term length by the number of characters appended.
  /// With `None`, appends the four characters `"null"`.
  ///
  /// # Returns
  ///
  /// `self` for chaining.
  fn append_str(&mut self, s: Option<&str>) -> Result<&mut Self>;

  /// Appends the characters of another [`CharTermAttribute`] in order,
  /// increasing the term length by that attribute's length.
  /// With `None`, appends the four characters `"null"`.
  ///
  /// # Returns
  ///
  /// `self` for chaining.
  fn append_term_attribute<C>(&mut self, term_att: Option<&mut C>) -> Result<&mut Self>
  where
    C: CharTermAttribute;
}

pub const NAME: &str = "CharTermAttribute";
