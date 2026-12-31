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
use crate::core::util::error::lucene_error::{LuceneError, Result};
use std::fmt::{self, Display, Formatter};

/// A reusable string builder with direct access to its UTF-16 backing array.
/// The logical length can be smaller than the initialized buffer.
pub struct OpenStringBuilder {
  buf: Vec<u16>,
  len: usize,
}

impl Default for OpenStringBuilder {
  fn default() -> Self {
    Self::new()
  }
}
impl OpenStringBuilder {
  pub fn new() -> Self {
    Self::with_capacity(32)
  }
  pub fn with_capacity(size: usize) -> Self {
    Self {
      buf: vec![0; size],
      len: 0,
    }
  }
  pub fn from_array(buf: Vec<u16>, len: usize) -> Self {
    Self { buf, len }
  }
  pub fn set_length(&mut self, len: usize) {
    self.len = len;
  }
  pub fn set(&mut self, arr: Vec<u16>, end: usize) {
    self.buf = arr;
    self.len = end;
  }
  pub fn get_array(&self) -> &[u16] {
    &self.buf
  }
  pub fn get_array_mut(&mut self) -> &mut [u16] {
    &mut self.buf
  }
  pub fn size(&self) -> usize {
    self.len
  }
  pub fn length(&self) -> usize {
    self.len
  }
  pub fn capacity(&self) -> usize {
    self.buf.len()
  }

  pub fn append(&mut self, csq: &[u16]) -> &mut Self {
    self.append_range(csq, 0, csq.len())
  }
  pub fn append_range(&mut self, csq: &[u16], start: usize, end: usize) -> &mut Self {
    self.reserve(end - start);
    self.unsafe_write_range(csq, start, end - start);
    self
  }
  pub fn append_char(&mut self, c: u16) -> &mut Self {
    self.write(c);
    self
  }
  pub fn char_at(&self, index: usize) -> u16 {
    self.buf[index]
  }
  pub fn set_char_at(&mut self, index: usize, ch: u16) {
    self.buf[index] = ch;
  }
  pub fn sub_sequence(&self, _start: usize, _end: usize) -> Result<&[u16]> {
    Err(LuceneError::unsupported_operation(""))
  }

  /// Writes into already reserved space. Rust bounds checks still apply.
  pub fn unsafe_write(&mut self, b: u16) {
    self.buf[self.len] = b;
    self.len += 1;
  }
  pub fn unsafe_write_int(&mut self, b: i32) {
    self.unsafe_write(b as u16);
  }
  pub fn unsafe_write_range(&mut self, b: &[u16], off: usize, len: usize) {
    self.buf[self.len..self.len + len].copy_from_slice(&b[off..off + len]);
    self.len += len;
  }

  fn resize(&mut self, len: usize) {
    let mut new_buf = vec![0; (self.buf.len() * 2).max(len)];
    new_buf[..self.len].copy_from_slice(&self.buf[..self.len]);
    self.buf = new_buf;
  }
  pub fn reserve(&mut self, num: usize) {
    if self.len + num > self.buf.len() {
      self.resize(self.len + num);
    }
  }
  pub fn write(&mut self, b: u16) {
    if self.len >= self.buf.len() {
      self.resize(self.len + 1);
    }
    self.unsafe_write(b);
  }
  pub fn write_int(&mut self, b: i32) {
    self.write(b as u16);
  }
  pub fn write_array(&mut self, b: &[u16]) {
    self.write_range(b, 0, b.len());
  }
  pub fn write_range(&mut self, b: &[u16], off: usize, len: usize) {
    self.reserve(len);
    self.unsafe_write_range(b, off, len);
  }
  pub fn write_builder(&mut self, arr: &Self) {
    // Lucene 10.1 uses the destination length here.
    self.write_range(&arr.buf, 0, self.len);
  }
  pub fn write_str(&mut self, s: &str) {
    self.reserve(s.encode_utf16().count());
    for unit in s.encode_utf16() {
      self.unsafe_write(unit);
    }
  }
  pub fn flush(&mut self) {}
  pub fn reset(&mut self) {
    self.len = 0;
  }
  pub fn to_char_array(&self) -> Vec<u16> {
    self.buf[..self.len].to_vec()
  }
}

impl Display for OpenStringBuilder {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    use std::fmt::Write;
    for ch in char::decode_utf16(self.buf[..self.len].iter().copied()) {
      f.write_char(ch.unwrap_or(char::REPLACEMENT_CHARACTER))?;
    }
    Ok(())
  }
}
