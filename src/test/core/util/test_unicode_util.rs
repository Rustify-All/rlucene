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

use crate::core::util::error::lucene_error::Result;
use crate::core::util::unicode_util::{UTF8CodePoint, UnicodeUtil};
use crate::test_framework::core::util::lucene_test_case::{at_least, random};
use crate::test_framework::core::util::test_util::TestUtil;

#[allow(dead_code)] // for quick search
struct TestUnicodeUtil;

#[test]
fn test_code_point_count() -> Result<()> {
  // TODO: When code-point counting is implemented, cover stray continuation bytes,
  // obsolete five- and six-byte sequences, truncated multibyte characters, valid mixed
  // widths and random Unicode strings.
  Ok(())
}

#[test]
fn test_utf8_to_utf32() -> Result<()> {
  // TODO: UnicodeUtil::utf8_to_utf32 has not been migrated.
  Ok(())
}

#[test]
fn test_utf8_code_point_at() -> Result<()> {
  let mut random = random();
  let num = at_least(&mut random, 50_000);
  let mut reuse = UTF8CodePoint::default();
  let mut expected = Vec::new();
  for _ in 0..num {
    let s = TestUtil::random_unicode_string(&mut random);
    let utf8 = s.as_bytes();
    expected.clear();
    expected.extend(s.chars().map(|ch| ch as i32));
    let mut pos = 0;
    let mut expected_upto = 0;
    while pos < utf8.len() {
      UnicodeUtil::code_point_at(utf8, pos, &mut reuse)?;
      assert_eq!(expected[expected_upto], reuse.code_point);
      expected_upto += 1;
      pos += reuse.num_bytes;
    }
    assert_eq!(utf8.len(), pos);
    assert_eq!(expected.len(), expected_upto);
  }
  Ok(())
}

#[test]
fn test_utf8_span_multiple_bytes() -> Result<()> {
  // TODO: Build one start state and one accepting state with ranges U+007F–U+0080,
  // U+07FF–U+0800 and U+FFFF–U+10000. After compilation, check all six encodings across
  // the three UTF-8 width boundaries.
  Ok(())
}

#[test]
fn test_new_string() -> Result<()> {
  let code_points = [0x103FF, 0x10FC00, 0xDBFF, 'A' as i32, -1];
  let first = char::from_u32(code_points[0] as u32).unwrap().to_string();
  let second = char::from_u32(code_points[1] as u32).unwrap().to_string();
  let first_second = format!("{first}{second}");

  assert_eq!(first, UnicodeUtil::new_string(&code_points, 0, 1)?);
  assert_eq!(first_second, UnicodeUtil::new_string(&code_points, 0, 2)?);
  assert_eq!(second, UnicodeUtil::new_string(&code_points, 1, 1)?);

  // String cannot contain unpaired UTF-16 surrogates, so cases containing code
  // point 0xDBFF must fail.
  assert!(UnicodeUtil::new_string(&code_points, 1, 2).is_err());
  assert!(UnicodeUtil::new_string(&code_points, 1, 3).is_err());
  assert!(UnicodeUtil::new_string(&code_points, 2, 2).is_err());
  assert!(UnicodeUtil::new_string(&code_points, 2, 3).is_err());
  assert!(UnicodeUtil::new_string(&code_points, 4, 5).is_err());
  // TODO: The negative count case cannot be expressed by Rust's usize count parameter.
  Ok(())
}

#[test]
fn test_utf8_utf16_chars_ref() -> Result<()> {
  // TODO: UnicodeUtil::utf8_to_utf16 with CharsRef output has not been migrated.
  Ok(())
}

#[test]
fn test_calc_utf16_to_utf8_length() -> Result<()> {
  // TODO: UnicodeUtil::calc_utf16_to_utf8_length has not been migrated.
  Ok(())
}
