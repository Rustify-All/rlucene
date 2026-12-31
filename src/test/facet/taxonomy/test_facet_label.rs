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
use crate::core::util::HashCode;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::facet::FacetField;
use crate::facet::sortedset::SortedSetDocValuesFacetField;
use crate::facet::taxonomy::{
  AssociationFacetField, FacetLabel, FloatAssociationFacetField, IntAssociationFacetField,
};
use crate::test_framework::core::util::lucene_test_case::{at_least_usize, random};
use crate::test_framework::core::util::test_util::TestUtil;
use std::any::Any;

#[allow(dead_code)]
struct TestFacetLabel;

#[test]
fn test_basic() -> Result<()> {
  assert_eq!(0, FacetLabel::new::<&str>(&[])?.length);
  assert_eq!(1, FacetLabel::new(&["hello"])?.length);
  assert_eq!(2, FacetLabel::new(&["hello", "world"])?.length);
  Ok(())
}

#[test]
fn test_to_string() -> Result<()> {
  // An empty path displays an empty component list after the label name.
  assert_eq!("FacetLabel: []", FacetLabel::new::<&str>(&[])?.to_string());
  // A single component needs no separator.
  assert_eq!(
    "FacetLabel: [hello]",
    FacetLabel::new(&["hello"])?.to_string()
  );
  // Separate multiple components with a comma and a space.
  assert_eq!(
    "FacetLabel: [hello, world]",
    FacetLabel::new(&["hello", "world"])?.to_string()
  );
  Ok(())
}

#[test]
fn test_get_component() -> Result<()> {
  let components: Vec<_> = (0..at_least_usize(&mut random(), 10))
    .map(|i| i.to_string())
    .collect();
  let cp = FacetLabel::new(&components.iter().map(String::as_str).collect::<Vec<_>>())?;
  for i in 0..components.len() {
    assert_eq!(i, cp.components[i].parse::<usize>().unwrap());
  }
  Ok(())
}

#[test]
fn test_default_constructor() -> Result<()> {
  // An empty component slice creates a zero-length path. Check both the stored length and its
  // displayed form.
  let p = FacetLabel::new::<&str>(&[])?;
  assert_eq!(0, p.length);
  assert_eq!("FacetLabel: []", p.to_string());
  Ok(())
}

#[test]
fn test_sub_path() -> Result<()> {
  let p = FacetLabel::new(&["hi", "there", "man"])?;
  assert_eq!(p.length, 3);

  let mut p1 = p.subpath(2);
  assert_eq!(2, p1.length);
  assert_eq!("FacetLabel: [hi, there]", p1.to_string());

  p1 = p.subpath(1);
  assert_eq!(1, p1.length);
  assert_eq!("FacetLabel: [hi]", p1.to_string());

  p1 = p.subpath(0);
  assert_eq!(0, p1.length);
  assert_eq!("FacetLabel: []", p1.to_string());

  // With all the following lengths, the prefix should be the whole path.
  for length in [3, -1, 4] {
    p1 = p.subpath(length);
    assert_eq!(3, p1.length);
    assert_eq!("FacetLabel: [hi, there, man]", p1.to_string());
    assert_eq!(p, p1);
  }
  Ok(())
}

#[test]
fn test_equals() -> Result<()> {
  assert_eq!(FacetLabel::new::<&str>(&[])?, FacetLabel::new::<&str>(&[])?);
  assert_ne!(FacetLabel::new::<&str>(&[])?, FacetLabel::new(&["hi"])?);
  let other: &dyn Any = &3i32;
  assert_ne!(
    Some(&FacetLabel::new::<&str>(&[])?),
    other.downcast_ref::<FacetLabel>()
  );
  assert_eq!(
    FacetLabel::new(&["hello", "world"])?,
    FacetLabel::new(&["hello", "world"])?
  );
  Ok(())
}

#[test]
fn test_hash_code() -> Result<()> {
  assert_eq!(
    FacetLabel::new::<&str>(&[])?.hash_code(),
    FacetLabel::new::<&str>(&[])?.hash_code()
  );
  assert_ne!(
    FacetLabel::new::<&str>(&[])?.hash_code(),
    FacetLabel::new(&["hi"])?.hash_code()
  );
  assert_eq!(
    FacetLabel::new(&["hello", "world"])?.hash_code(),
    FacetLabel::new(&["hello", "world"])?.hash_code()
  );
  Ok(())
}

#[test]
fn test_long_hash_code() -> Result<()> {
  assert_eq!(
    FacetLabel::new::<&str>(&[])?.long_hash_code(),
    FacetLabel::new::<&str>(&[])?.long_hash_code()
  );
  assert_ne!(
    FacetLabel::new::<&str>(&[])?.long_hash_code(),
    FacetLabel::new(&["hi"])?.long_hash_code()
  );
  assert_eq!(
    FacetLabel::new(&["hello", "world"])?.long_hash_code(),
    FacetLabel::new(&["hello", "world"])?.long_hash_code()
  );
  Ok(())
}

#[test]
fn test_array_constructor() -> Result<()> {
  let p = FacetLabel::new(&["hello", "world", "yo"])?;
  assert_eq!(3, p.length);
  assert_eq!("FacetLabel: [hello, world, yo]", p.to_string());
  Ok(())
}

#[test]
fn test_compare_to() -> Result<()> {
  let p = FacetLabel::new(&["a", "b", "c", "d"])?;
  let mut pother = FacetLabel::new(&["a", "b", "c", "d"])?;
  assert_eq!(0, pother.compare_to(&p));
  assert_eq!(0, p.compare_to(&pother));
  pother = FacetLabel::new::<&str>(&[])?;
  assert!(pother.compare_to(&p) < 0);
  assert!(p.compare_to(&pother) > 0);
  pother = FacetLabel::new(&["a", "b_", "c", "d"])?;
  assert!(pother.compare_to(&p) > 0);
  assert!(p.compare_to(&pother) < 0);
  pother = FacetLabel::new(&["a", "b", "c"])?;
  assert!(pother.compare_to(&p) < 0);
  assert!(p.compare_to(&pother) > 0);
  pother = FacetLabel::new(&["a", "b", "c", "e"])?;
  assert!(pother.compare_to(&p) > 0);
  assert!(p.compare_to(&pother) < 0);
  Ok(())
}

#[test]
fn test_empty_null_components() {
  // LUCENE-4724 rejects both empty strings and missing components at any position.
  let components_tests: &[&[Option<&str>]] = &[
    &[Some(""), Some("test")],              // empty in the beginning
    &[Some("test"), Some("")],              // empty in the end
    &[Some("test"), Some(""), Some("foo")], // empty in the middle
    &[None, Some("test")],                  // missing at the beginning
    &[Some("test"), None],                  // missing at the end
    &[Some("test"), None, Some("foo")],     // missing in the middle
  ];
  fn expect_illegal_argument<T>(result: Result<T>) {
    assert!(
      matches!(result, Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_)))
    );
  }
  // Apply the same validation to the label and all the field representations.
  for &components in components_tests {
    expect_illegal_argument(FacetLabel::new(components));
    expect_illegal_argument(FacetField::new("dim", components));
    expect_illegal_argument(AssociationFacetField::new(
      BytesRef::new(),
      "dim",
      components,
    ));
    expect_illegal_argument(IntAssociationFacetField::new(17, "dim", components));
    expect_illegal_argument(FloatAssociationFacetField::new(17.0, "dim", components));
  }

  expect_illegal_argument(FacetField::new(None, &["abc"]));
  expect_illegal_argument(FacetField::new("", &["abc"]));
  expect_illegal_argument(IntAssociationFacetField::new(17, None, &["abc"]));
  expect_illegal_argument(IntAssociationFacetField::new(17, "", &["abc"]));
  expect_illegal_argument(FloatAssociationFacetField::new(17.0, None, &["abc"]));
  expect_illegal_argument(FloatAssociationFacetField::new(17.0, "", &["abc"]));
  expect_illegal_argument(AssociationFacetField::new(BytesRef::new(), None, &["abc"]));
  expect_illegal_argument(AssociationFacetField::new(BytesRef::new(), "", &["abc"]));
  expect_illegal_argument(SortedSetDocValuesFacetField::new(None, &["abc"]));
  expect_illegal_argument(SortedSetDocValuesFacetField::new("", &["abc"]));
  expect_illegal_argument(SortedSetDocValuesFacetField::new("dim", &[""]));
}

#[test]
fn test_long_path() {
  let mut random = random();
  let big_comp = loop {
    let len = FacetLabel::MAX_CATEGORY_PATH_LENGTH;
    let big_comp = TestUtil::random_simple_string_range(&mut random, len, len);
    if big_comp.contains('\u{001f}') {
      continue;
    }
    break big_comp;
  };
  // The component alone reaches the limit. Adding the dimension and separator must exceed it.
  let long_path = big_comp;
  assert!(matches!(FacetLabel::new(&["dim", long_path.as_str()]),
    Err(error) if matches!(error.kind(), LuceneErrorKind::IllegalArgument(_))));
}
