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

/*
 * Some of this code came from the excellent Unicode
 * conversion examples from:
 *
 *   http://www.unicode.org/Public/PROGRAMS/CVTUTF
 *
 * Full Copyright for that code follows:
 */

/*
 * Copyright 2001-2004 Unicode, Inc.
 *
 * Disclaimer
 *
 * This source code is provided as is by Unicode, Inc. No claims are
 * made as to fitness for any particular purpose. No warranties of any
 * kind are expressed or implied. The recipient agrees to determine
 * applicability of information provided. If this file has been
 * purchased on magnetic or optical media from Unicode, Inc., the
 * sole remedy for any claim will be exchange of defective media
 * within 90 days of receipt.
 *
 * Limitations on Rights to Redistribute This Code
 *
 * Unicode, Inc. hereby grants the right to freely use the information
 * supplied in this file in the creation of products supporting the
 * Unicode Standard, and to make copies of this file in any form
 * for internal or external distribution as long as this notice
 * remains attached.
 */

/*
 * Additional code came from the IBM ICU library.
 *
 *  http://www.icu-project.org
 *
 * Full Copyright for that code follows.
 */

/*
 * Copyright (C) 1999-2010, International Business Machines
 * Corporation and others.  All Rights Reserved.
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, and/or sell copies of the
 * Software, and to permit persons to whom the Software is furnished to do so,
 * provided that the above copyright notice(s) and this permission notice appear
 * in all copies of the Software and that both the above copyright notice(s) and
 * this permission notice appear in supporting documentation.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF THIRD PARTY RIGHTS.
 * IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE BE
 * LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES, OR
 * ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER
 * IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT
 * OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
 *
 * Except as contained in this notice, the name of a copyright holder shall not
 * be used in advertising or otherwise to promote the sale, use or other
 * dealings in this Software without prior written authorization of the
 * copyright holder.
 */

use crate::core::util::error::lucene_error::LuceneError;
use crate::core::util::error::lucene_error::Result;

/// Internal Unicode conversion utilities. Lucene uses reusable buffers for
/// UTF-16 to UTF-8 conversion to avoid allocating a fresh byte array for
/// every string. Rust strings already contain UTF-8.
pub struct UnicodeUtil;
impl UnicodeUtil {
  pub const UNI_SUR_HIGH_START: i32 = 0xD800;
  pub const UNI_SUR_HIGH_END: i32 = 0xDBFF;
  pub const UNI_SUR_LOW_START: i32 = 0xDC00;
  pub const UNI_SUR_LOW_END: i32 = 0xDFFF;
  /// Maximum number of UTF-8 bytes per UTF-16 code unit.
  pub const MAX_UTF8_BYTES_PER_CHAR: i32 = 3;
  /// Decodes the code point at byte offset `pos` in `utf8` into `reuse` and
  /// records its encoded length in bytes. The input must be valid UTF-8 and
  /// `pos` must point at a leading byte. This method neither resynchronizes
  /// nor fully validates the sequence. Invalid input can yield an error,
  /// an incorrect result or an out-of-bounds panic.
  pub(crate) fn code_point_at<'a>(
    utf8: &[u8],
    pos: usize,
    reuse: &'a mut UTF8CodePoint,
  ) -> Result<&'a mut UTF8CodePoint> {
    if pos >= utf8.len() {
      return Err(LuceneError::illegal_argument(format!(
        "Position {} out of bounds for utf8 array of length {}",
        pos,
        utf8.len()
      )));
    }

    let lead_byte = utf8[pos] as usize;
    let num_bytes = UTF8_CODE_LENGTH[lead_byte];

    if num_bytes == i32::MIN {
      return Err(LuceneError::illegal_argument(format!(
        "Invalid UTF8 header byte: 0x{lead_byte:X}"
      )));
    }

    reuse.num_bytes = num_bytes as usize;

    let mut v: i32;
    match num_bytes {
      1 => {
        reuse.code_point = lead_byte as i32;
        return Ok(reuse);
      },
      2 => v = (lead_byte & 0b0001_1111) as i32, // 5 useful bits.
      3 => v = (lead_byte & 0b0000_1111) as i32, // 4 useful bits.
      4 => v = (lead_byte & 0b0000_0111) as i32, // 3 useful bits.
      _ => {
        return Err(LuceneError::illegal_argument(format!(
          "Invalid UTF8 header byte: 0x{lead_byte:X}"
        )));
      },
    }

    let limit = pos + reuse.num_bytes;
    let mut i = pos + 1;
    while i < limit {
      // Check for a truncated sequence before reading past the input.
      if i >= utf8.len() {
        return Err(LuceneError::illegal_argument("UTF-8 sequence truncated"));
      }
      v = (v << 6) | ((utf8[i] & 0b0011_1111) as i32);
      i += 1;
    }
    reuse.code_point = v;

    Ok(reuse)
  }
  /// Creates a string from `count` code points in `code_points`, starting at
  /// `offset`. Both indices count code points.
  ///
  /// Returns an `IllegalArgument` error if the requested range extends beyond
  /// the slice or if any code point is an invalid Unicode scalar value.
  /// The caller must ensure that `offset + count` does not overflow.
  pub fn new_string(code_points: &[i32], offset: usize, count: usize) -> Result<String> {
    if offset + count > code_points.len() {
      return Err(LuceneError::illegal_argument(
        "offset + count out of bounds",
      ));
    }

    let mut result = String::with_capacity(count);

    for &cp in &code_points[offset..offset + count] {
      if !(0..=0x10FFFF).contains(&cp) {
        return Err(LuceneError::illegal_argument(format!(
          "Invalid code point: {cp}"
        )));
      }

      if let Some(c) = std::char::from_u32(cp as u32) {
        result.push(c);
      } else {
        return Err(LuceneError::illegal_argument(format!(
          "Invalid Unicode scalar value: {cp}"
        )));
      }
    }

    Ok(result)
  }
  /// Returns the UTF-8 width for the code point number `code` (one to four bytes).
  /// Lucene's `maxUTF8Length` instead bounds a whole UTF-16 string by multiplying
  /// its length in code units by [`Self::MAX_UTF8_BYTES_PER_CHAR`].
  pub fn max_utf8_length(code: i32) -> Result<usize> {
    match code {
      0x0000..=0x007F => Ok(1),    // ASCII
      0x0080..=0x07FF => Ok(2),    // 2-byte UTF-8
      0x0800..=0xFFFF => Ok(3),    // 3-byte UTF-8
      0x10000..=0x10FFFF => Ok(4), // 4-byte UTF-8
      _ => Err(LuceneError::illegal_argument("Invalid Unicode code point")),
    }
  }
}

/// A code point and the number of bytes in its UTF-8 representation.
#[derive(Debug, Clone, Copy, Default)]
pub struct UTF8CodePoint {
  pub code_point: i32,
  pub num_bytes: usize,
}
// Adapted from Python 3.1.2, Objects/unicodeobject.c. The original table
// covered the longer sequences described by RFC 2279. RFC 3629 disallows
// five- and six-byte sequences. Entries for prefixes 0xF8 through 0xFF,
// including the invalid bytes 0xFE and 0xFF, are omitted.
/// Maps a UTF-8 leading byte to the sequence length. Within this table,
/// `i32::MIN` marks bytes that cannot begin a sequence.
pub(crate) static UTF8_CODE_LENGTH: [i32; 248] = {
  const V: i32 = i32::MIN;
  [
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0x00
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0x10
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0x20
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0x30
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0x40
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0x50
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0x60
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0x70
    V, V, V, V, V, V, V, V, V, V, V, V, V, V, V, V, // 0x80
    V, V, V, V, V, V, V, V, V, V, V, V, V, V, V, V, // 0x90
    V, V, V, V, V, V, V, V, V, V, V, V, V, V, V, V, // 0xA0
    V, V, V, V, V, V, V, V, V, V, V, V, V, V, V, V, // 0xB0
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, // 0xC0
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, // 0xD0
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, // 0xE0
    4, 4, 4, 4, 4, 4, 4, 4,
  ]
};
