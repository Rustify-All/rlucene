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
//! Character processing, tokenization and resource loading utilities.

pub use crate::core::analysis::util::char_tokenizer;

pub mod char_array_iterator;
pub mod csv_util;
pub mod elision_filter;
pub mod elision_filter_factory;
pub mod filesystem_resource_loader;
pub mod open_string_builder;
pub mod rolling_char_buffer;
pub mod segmenting_tokenizer_base;
pub mod stemmer_util;
pub mod unicode_props;
pub(super) mod zip_entry_reader;

/// Decodes mapping and word delimiter rules into UTF-16 code units. Each `\u` escape consumes
/// four units, so escaped surrogate pairs remain available to the caller as two units.
///
/// The short escapes `\n`, `\t`, `\r`, `\b` and `\f` denote control characters. Other escaped
/// characters lose the backslash. A trailing backslash, an incomplete Unicode escape or an
/// invalid hexadecimal value returns an error.
pub(super) fn parse_escaped_chars(
  s: &str,
) -> crate::core::util::error::lucene_error::Result<Box<[u16]>> {
  use crate::core::analysis::character::Character;
  use crate::core::util::error::lucene_error::LuceneError;

  let invalid = || LuceneError::illegal_argument(format!("Invalid escaped char in [{s}]"));
  let mut units = s.encode_utf16();
  let mut out = Vec::with_capacity(s.len().min(256));
  while let Some(mut c) = units.next() {
    if c == u16::from(b'\\') {
      c = units.next().ok_or_else(invalid)?;
      if c <= 127 {
        c = match c as u8 {
          b'n' => 10,
          b't' => 9,
          b'r' => 13,
          b'b' => 8,
          b'f' => 12,
          b'u' => {
            let mut hex = [0; 4];
            for h in &mut hex {
              *h = units.next().ok_or_else(invalid)?;
            }
            // Map Unicode decimal digits and full-width hex letters to ASCII before radix
            // conversion to preserve the accepted escape syntax.
            let bytes = hex.map(|unit| {
              if unit < 128 {
                return unit as u8;
              }
              let ch = char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER);
              if Character::is_digit(ch) {
                b'0' + Character::get_numeric_value(ch)
              } else if ('Ａ'..='Ｆ').contains(&ch) || ('ａ'..='ｆ').contains(&ch) {
                (unit - 0xfee0) as u8
              } else {
                0
              }
            });
            let digits = std::str::from_utf8(&bytes)?;
            i32::from_str_radix(digits, 16).map_err(|_| {
              LuceneError::number_format(format!(
                "For input string: \"{}\" under radix 16",
                String::from_utf16_lossy(&hex)
              ))
            })? as u16
          },
          _ => c,
        };
      }
    }
    if out.len() == 256 {
      return Err(LuceneError::array_index_out_of_bounds(
        "Index 256 out of bounds for length 256",
      ));
    }
    out.push(c);
  }
  Ok(out.into_boxed_slice())
}
