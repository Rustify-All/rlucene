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
use crate::core::analysis::token_attributes::char_term_attribute_impl::{
  CharTermAttributeImpl, EmptyAttributeImpl,
};
use crate::core::util::error::lucene_error::{LuceneError, LuceneErrorKind, Result};
use regex::Regex;
use std::hash::{DefaultHasher, Hash, Hasher};

#[allow(dead_code)] // for quick search
struct TestCharTermAttributeImpl;

#[test]
fn test_resize() -> Result<()> {
  let mut t = CharTermAttributeImpl::new().unwrap();
  let content = ['h', 'e', 'l', 'l', 'o'];
  t.copy_buffer(&content, 0, content.len())?;

  for i in 0..2000 {
    let buf = t.resize_buffer(i)?;
    assert!(
      i <= buf.len(),
      "buffer.len() = {}, expected >= {}",
      buf.len(),
      i
    );
    assert_eq!(t.to_string(), "hello");
  }
  Ok(())
}
#[test]
#[ignore = "Java-only: Rust uses usize for lengths, so a negative length cannot be supplied"]
fn test_set_length() -> Result<()> {
  test_not_required_in_rust_lucene!();
}
#[test]
fn test_grow() -> Result<()> {
  let mut t = CharTermAttributeImpl::new().unwrap();
  let mut buf = String::from("ab");
  for _ in 0..20 {
    let chars: Vec<char> = buf.chars().collect();
    t.copy_buffer(&chars, 0, chars.len())?;
    assert_eq!(buf.len(), t.length());
    assert_eq!(buf, t.to_string());
    buf.extend_from_within(..);
  }
  assert_eq!(1_048_576, t.length());

  // Repeat with a growable string as the append source.
  let mut t = CharTermAttributeImpl::new().unwrap();
  let mut buf = String::from("ab");
  for _ in 0..20 {
    t.set_empty().append_str(Some(&buf))?;
    assert_eq!(buf.len(), t.length());
    let term = t.to_string();
    assert_eq!(buf, term);
    buf.push_str(&term);
  }
  assert_eq!(1_048_576, t.length());

  // Grow the term slowly, one character at a time.
  let mut t = CharTermAttributeImpl::new().unwrap();
  let mut buf = String::from("a");
  for _ in 0..20_000 {
    t.set_empty().append_str(Some(&buf))?;
    assert_eq!(buf.len(), t.length());
    assert_eq!(buf, t.to_string());
    buf.push('a');
  }
  assert_eq!(20_000, t.length());
  Ok(())
}
#[test]
fn test_to_string() -> Result<()> {
  let mut t = CharTermAttributeImpl::new().unwrap();
  let b = ['a', 'l', 'o', 'h', 'a'];
  t.copy_buffer(&b, 0, 5)?;
  assert_eq!(t.to_string(), "aloha");

  t.set_empty().append_str(Some("hi there"))?;
  assert_eq!(t.to_string(), "hi there");
  Ok(())
}

#[test]
fn test_clone() -> Result<()> {
  let mut t = CharTermAttributeImpl::new().unwrap();
  let content = ['h', 'e', 'l', 'l', 'o'];
  t.copy_buffer(&content, 0, 5)?;

  let copy = assert_clone_is_equal(&t);
  assert_eq!(t.to_string(), copy.to_string());
  Ok(())
}

#[test]
fn test_equals() -> Result<()> {
  let mut t1a = CharTermAttributeImpl::new().unwrap();
  let content1a = ['h', 'e', 'l', 'l', 'o'];
  t1a.copy_buffer(&content1a, 0, 5)?;

  let mut t1b = CharTermAttributeImpl::new().unwrap();
  let content1b = ['h', 'e', 'l', 'l', 'o'];
  t1b.copy_buffer(&content1b, 0, 5)?;

  let mut t2 = CharTermAttributeImpl::new().unwrap();
  let content2 = ['h', 'e', 'l', 'l', 'o', '2'];
  t2.copy_buffer(&content2, 0, 6)?;

  assert!(t1a == t1b);
  assert!(t1a != t2);
  assert!(t2 != t1b);
  Ok(())
}
#[test]
fn test_copy_to() -> Result<()> {
  let t = CharTermAttributeImpl::new().unwrap();
  let copy = assert_copy_is_equal(&t);
  assert_eq!(t.to_string(), "");
  assert_eq!(copy.to_string(), "");

  let mut t = CharTermAttributeImpl::new().unwrap();
  let content = ['h', 'e', 'l', 'l', 'o'];
  t.copy_buffer(&content, 0, 5)?;

  let copy = assert_copy_is_equal(&t);
  assert_eq!(t.to_string(), copy.to_string());
  Ok(())
}

#[test]
#[ignore = "Java-only: AttributeImpl reflection is replaced by statically dispatched Rust traits"]
fn test_attribute_reflection() -> Result<()> {
  test_not_required_in_rust_lucene!();
}
#[test]
fn test_char_sequence_interface() -> Result<()> {
  let s = "0123456789";
  let mut t = CharTermAttributeImpl::new().unwrap();
  t.append_str(Some(s))?;

  assert_eq!(s.len(), t.length());

  let sub_sub_sequence = t.sub_sequence(1, 3)?;
  assert_eq!(['1', '2'].as_slice(), sub_sub_sequence);
  let sub_sub_sequence = t.sub_sequence(0, s.len())?;
  assert_eq!(
    ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'].as_slice(),
    sub_sub_sequence
  );

  let re_full = Regex::new(r"^01\d+$").unwrap();
  assert!(re_full.is_match(&t.to_string()));

  let re_sub = Regex::new(r"^34$").unwrap();
  let sub_sub_sequence: String = t.sub_sequence(3, 5)?.iter().collect();
  assert!(re_sub.is_match(&sub_sub_sequence));

  let sub_sub_sequence = t.sub_sequence(3, 7)?;
  assert_eq!(['3', '4', '5', '6'].as_slice(), sub_sub_sequence);

  for (i, ch) in s.chars().enumerate() {
    assert_eq!(ch, t.char_at(i)?)
  }
  Ok(())
}
#[test]
fn test_appendable_interface() -> Result<()> {
  let mut t = CharTermAttributeImpl::new().unwrap();
  let formatted = format!("{}", 1234);
  t.append_str(Some(&formatted))?;
  assert_eq!("1234", t.to_string());
  let formatted = format!("{}", 5678);
  t.append_str(Some(&formatted))?;
  assert_eq!("12345678", t.to_string());
  t.append_char('9')?;
  assert_eq!("123456789", t.to_string());
  t.append_str(Some("0"))?;
  assert_eq!("1234567890", t.to_string());
  t.append_range(Some("0123456789"), 1, 3)?;
  assert_eq!("123456789012", t.to_string());
  t.append_range(Some("0123456789"), 3, 5)?;
  assert_eq!("12345678901234", t.to_string());
  let sequence = t.to_string();
  t.append_str(Some(&sequence))?;
  assert_eq!("1234567890123412345678901234", t.to_string());
  t.append_range(Some("0123456789"), 5, 7)?;
  assert_eq!("123456789012341234567890123456", t.to_string());
  let sequence = t.to_string();
  t.append_str(Some(&sequence))?;
  assert_eq!(
    "123456789012341234567890123456123456789012341234567890123456",
    t.to_string()
  );
  // Append just the character at index 1. The end of the range is exclusive.
  let buf = "34567";
  assert_eq!("34567", buf);
  t.set_empty().append_range(Some(buf), 1, 2)?;
  assert_eq!("4", t.to_string());
  let mut t2 = CharTermAttributeImpl::new().unwrap();
  t2.append_str(Some("test"))?;
  t.append_term_attribute(Some(&mut t2))?;
  assert_eq!("4test", t.to_string());
  let t2_sequence = t2.to_string();
  t.append_range(Some(&t2_sequence), 1, 2)?;
  assert_eq!("4teste", t.to_string());

  assert!(matches!(
    (t.append_range(Some(&t2_sequence), 1, 5))
      .as_ref()
      .map_err(LuceneError::kind),
    Err(LuceneErrorKind::ArrayIndexOutOfBounds(_))
  ));

  assert!(matches!(
    (t.append_range(Some(&t2_sequence), 1, 0))
      .as_ref()
      .map_err(LuceneError::kind),
    Err(LuceneErrorKind::ArrayIndexOutOfBounds(_))
  ));

  t.append_str(None)?;
  assert_eq!("4testenull", t.to_string());
  Ok(())
}
#[test]
fn test_appendable_interface_with_longsequences() -> Result<()> {
  let mut t = CharTermAttributeImpl::new().unwrap();
  let sequence = "01234567890123456789012345678901234567890123456789";
  t.append_str(Some(sequence))?;
  t.append_range(Some(sequence), 3, 50)?;
  assert_eq!(
    "0123456789012345678901234567890123456789012345678934567890123456789012345678901234567890123456789",
    t.to_string()
  );
  let sequence = String::from("01234567890123456789");
  t.set_empty().append_range(Some(&sequence), 5, 17)?;
  assert_eq!("567890123456", t.to_string());
  let sequence = t.to_string();
  t.append_str(Some(&sequence))?;
  assert_eq!("567890123456567890123456", t.to_string());
  // Append the 13 interior characters, omitting the first and last digits.
  let buf = "345678901234567";
  assert_eq!("345678901234567", buf);
  t.set_empty().append_range(Some(buf), 1, 14)?;
  assert_eq!("4567890123456", t.to_string());

  // Exercise the string-slice path with a longer sequence borrowed from
  // an owned string.
  let long_test_string = String::from("012345678901234567890123456789");
  t.append_str(Some(&long_test_string))?;
  assert_eq!("4567890123456012345678901234567890123456789", t.to_string());
  Ok(())
}
#[test]
fn test_non_char_sequence_append() -> Result<()> {
  let mut t = CharTermAttributeImpl::new().unwrap();

  t.append_str(Some("0123456789"))?
    .append_str(Some("0123456789"))?;
  assert_eq!(t.to_string(), "01234567890123456789");

  let sb = String::from("0123456789");
  t.append_str(Some(&sb))?;
  assert_eq!(t.to_string(), "012345678901234567890123456789");

  let mut t2 = CharTermAttributeImpl::new().unwrap();
  t2.append_str(Some("test"))?;
  t.append_term_attribute(Some(&mut t2))?;
  assert_eq!(t.to_string(), "012345678901234567890123456789test");

  t.append_str(None)?
    .append_str(None)?
    .append_term_attribute::<CharTermAttributeImpl<EmptyAttributeImpl>>(None)?;
  assert_eq!(
    t.to_string(),
    "012345678901234567890123456789testnullnullnull"
  );
  Ok(())
}

#[test]
fn test_exceptions() -> Result<()> {
  let mut t = CharTermAttributeImpl::new().unwrap();
  t.append_str(Some("test"))?;
  assert_eq!(t.to_string(), "test");

  let v = t.char_at(4);
  matches!(
    v.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::ArrayIndexOutOfBounds(_))
  );

  let v = t.sub_sequence(0, 5);
  matches!(
    v.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::ArrayIndexOutOfBounds(_))
  );

  let v = t.sub_sequence(5, 0);
  matches!(
    v.as_ref().map_err(LuceneError::kind),
    Err(LuceneErrorKind::ArrayIndexOutOfBounds(_))
  );
  Ok(())
}
pub fn assert_clone_is_equal<T>(att: &T) -> T
where
  T: Clone + PartialEq + Hash,
{
  let cloned = att.clone();
  assert!(att == &cloned);
  let mut hash1 = DefaultHasher::new();
  att.hash(&mut hash1);
  let mut hash2 = DefaultHasher::new();
  cloned.hash(&mut hash2);
  assert_eq!(
    hash1.finish(),
    hash2.finish(),
    "Clone's hashcode must be equal"
  );
  cloned
}
pub fn assert_copy_is_equal<T>(att: &T) -> T
where
  T: Clone + PartialEq + Hash,
{
  let copy = att.clone();

  assert!(att == &copy);

  let mut hash1 = DefaultHasher::new();
  att.hash(&mut hash1);
  let mut hash2 = DefaultHasher::new();
  copy.hash(&mut hash2);
  assert_eq!(
    hash1.finish(),
    hash2.finish(),
    "Copid instance's hashcode must be equal"
  );

  copy
}

// The original disabled append experiment measured the cost of runtime
// type checks to choose the length threshold for the generic character loop.
// It built strings of lengths 1 through 32 by appending successive digits modulo
// ten. Each length contributed six inputs: a character term attribute, a string,
// a string builder, a synchronized string buffer, a wrapped character array
// and a custom sequence forwarding character access, length, slicing and display.
// The timed loop cleared the term and appended a random one of the 192 sequences
// 100,000,000 times, then reported elapsed wall time in seconds. Rust dispatches
// the different input kinds through separate append methods.
