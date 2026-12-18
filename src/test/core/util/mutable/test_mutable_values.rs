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
use crate::core::index::BytesRef;
use crate::core::util::error::lucene_error::Result;
use crate::core::util::mutable::mutable_value::MutableValue;
use crate::core::util::mutable::mutable_value_bool::MutableValueBool;
use crate::core::util::mutable::mutable_value_double::MutableValueDouble;
use crate::core::util::mutable::mutable_value_float::MutableValueFloat;
use crate::core::util::mutable::mutable_value_int::MutableValueInt;
use crate::core::util::mutable::mutable_value_long::MutableValueLong;
use crate::core::util::mutable::mutable_value_str::MutableValueStr;
use std::cmp::Ordering;

#[allow(dead_code)] // for quick search
struct TestMutableValues;

#[test]
fn test_str() -> Result<()> {
  let mut xxx = MutableValueStr::default();
  assert!(xxx.value.get_bytes_ref() == &BytesRef::<Vec<u8>>::new());
  assert!(xxx.exists);
  assert_sanity(&xxx)?;
  let mut yyy = MutableValueStr::default();
  assert_sanity(&yyy)?;

  assert_equality(&xxx, &yyy);

  xxx.exists = false;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.exists = false;
  assert_equality(&xxx, &yyy);

  xxx.value.clear();
  xxx.value.copy_chars_from_string("zzz")?;
  xxx.exists = true;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.value.clear();
  yyy.value.copy_chars_from_string("aaa")?;
  yyy.exists = true;
  assert_sanity(&yyy)?;
  assert_in_equality(&xxx, &yyy);
  assert_eq!(Ordering::Greater, xxx.compare_to(&yyy));
  assert_eq!(Ordering::Less, yyy.compare_to(&xxx));

  xxx.copy(&yyy)?;
  assert_sanity(&xxx)?;
  assert_equality(&xxx, &yyy);

  // Special BytesRef considerations: clear the length but leave the bytes alone.
  xxx.exists = false;
  xxx.value.clear();
  assert_in_equality(&xxx, &yyy);

  yyy.exists = false;
  yyy.value.clear();
  assert_equality(&xxx, &yyy);
  Ok(())
}

#[test]
fn test_double() -> Result<()> {
  let mut xxx = MutableValueDouble::default();
  assert_eq!(0.0, xxx.value);
  assert!(xxx.exists);
  assert_sanity(&xxx)?;
  let mut yyy = MutableValueDouble::default();
  assert_sanity(&yyy)?;

  assert_equality(&xxx, &yyy);

  xxx.exists = false;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.exists = false;
  assert_equality(&xxx, &yyy);

  xxx.value = 42.0;
  xxx.exists = true;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.value = -99.0;
  yyy.exists = true;
  assert_sanity(&yyy)?;
  assert_in_equality(&xxx, &yyy);
  assert_eq!(Ordering::Greater, xxx.compare_to(&yyy));
  assert_eq!(Ordering::Less, yyy.compare_to(&xxx));

  xxx.copy(&yyy)?;
  assert_sanity(&xxx)?;
  assert_equality(&xxx, &yyy);
  Ok(())
}

#[test]
fn test_int() -> Result<()> {
  let mut xxx = MutableValueInt::default();
  assert_eq!(0, xxx.value);
  assert!(xxx.exists);
  assert_sanity(&xxx)?;
  let mut yyy = MutableValueInt::default();
  assert_sanity(&yyy)?;

  assert_equality(&xxx, &yyy);

  xxx.exists = false;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.exists = false;
  assert_equality(&xxx, &yyy);

  xxx.value = 42;
  xxx.exists = true;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.value = -99;
  yyy.exists = true;
  assert_sanity(&yyy)?;
  assert_in_equality(&xxx, &yyy);
  assert_eq!(Ordering::Greater, xxx.compare_to(&yyy));
  assert_eq!(Ordering::Less, yyy.compare_to(&xxx));

  xxx.copy(&yyy)?;
  assert_sanity(&xxx)?;
  assert_equality(&xxx, &yyy);
  Ok(())
}

#[test]
fn test_float() -> Result<()> {
  let mut xxx = MutableValueFloat::default();
  assert_eq!(0.0, xxx.value);
  assert!(xxx.exists);
  assert_sanity(&xxx)?;
  let mut yyy = MutableValueFloat::default();
  assert_sanity(&yyy)?;

  assert_equality(&xxx, &yyy);

  xxx.exists = false;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.exists = false;
  assert_equality(&xxx, &yyy);

  xxx.value = 42.0;
  xxx.exists = true;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.value = -99.0;
  yyy.exists = true;
  assert_sanity(&yyy)?;
  assert_in_equality(&xxx, &yyy);
  assert_eq!(Ordering::Greater, xxx.compare_to(&yyy));
  assert_eq!(Ordering::Less, yyy.compare_to(&xxx));

  xxx.copy(&yyy)?;
  assert_sanity(&xxx)?;
  assert_equality(&xxx, &yyy);
  Ok(())
}

#[test]
fn test_long() -> Result<()> {
  let mut xxx = MutableValueLong::default();
  assert_eq!(0, xxx.value);
  assert!(xxx.exists);
  assert_sanity(&xxx)?;
  let mut yyy = MutableValueLong::default();
  assert_sanity(&yyy)?;

  assert_equality(&xxx, &yyy);

  xxx.exists = false;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.exists = false;
  assert_equality(&xxx, &yyy);

  xxx.value = 42;
  xxx.exists = true;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.value = -99;
  yyy.exists = true;
  assert_sanity(&yyy)?;
  assert_in_equality(&xxx, &yyy);
  assert_eq!(Ordering::Greater, xxx.compare_to(&yyy));
  assert_eq!(Ordering::Less, yyy.compare_to(&xxx));

  xxx.copy(&yyy)?;
  assert_sanity(&xxx)?;
  assert_equality(&xxx, &yyy);
  Ok(())
}

#[test]
fn test_bool() -> Result<()> {
  let mut xxx = MutableValueBool::default();
  assert!(!xxx.value);
  assert!(xxx.exists);
  assert_sanity(&xxx)?;
  let mut yyy = MutableValueBool::default();
  assert_sanity(&yyy)?;

  assert_equality(&xxx, &yyy);

  xxx.exists = false;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.exists = false;
  assert_equality(&xxx, &yyy);

  xxx.value = true;
  xxx.exists = true;
  assert_sanity(&xxx)?;
  assert_in_equality(&xxx, &yyy);

  yyy.value = false;
  yyy.exists = true;
  assert_sanity(&yyy)?;
  assert_in_equality(&xxx, &yyy);
  assert_eq!(Ordering::Greater, xxx.compare_to(&yyy));
  assert_eq!(Ordering::Less, yyy.compare_to(&xxx));

  xxx.copy(&yyy)?;
  assert_sanity(&xxx)?;
  assert_equality(&xxx, &yyy);
  Ok(())
}

fn assert_sanity<T: MutableValue>(x: &T) -> Result<()> {
  assert_equality(x, x);
  let y = x.duplicate()?;
  assert_equality(x, &y);
  Ok(())
}

fn assert_equality<T: MutableValue>(x: &T, y: &T) {
  assert_eq!(x.hash_code(), y.hash_code());
  assert!(x == y);
  assert!(y == x);
  assert!(x.equals_same_type(y));
  assert!(y.equals_same_type(x));
  assert_eq!(Ordering::Equal, x.compare_to(y));
  assert_eq!(Ordering::Equal, y.compare_to(x));
  assert_eq!(Ordering::Equal, x.compare_same_type(y));
  assert_eq!(Ordering::Equal, y.compare_same_type(x));
}

fn assert_in_equality<T: MutableValue>(x: &T, y: &T) {
  assert!(x != y);
  assert!(y != x);
  assert!(!x.equals_same_type(y));
  assert!(!y.equals_same_type(x));
  assert_ne!(Ordering::Equal, x.compare_to(y));
  assert_ne!(Ordering::Equal, y.compare_to(x));
}
