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
use crate::analysis::common::analysis_impl::path::reverse_path_hierarchy_tokenizer::{
  DEFAULT_DELIMITER, DEFAULT_SKIP, ReversePathHierarchyTokenizer,
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, assert_token_stream_contents18, check_random_data_with_options,
  new_attribute_factory,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestReversePathHierarchyTokenizer;

#[test]
fn test_basic_reverse() -> Result<()> {
  let path = "/a/b/c";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    DEFAULT_SKIP,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["/a/b/c", "a/b/c", "b/c", "c"],
    Some(&[0, 1, 3, 5]),
    Some(&[6, 6, 6, 6]),
    Some(&[1, 1, 1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_end_of_delimiter_reverse() -> Result<()> {
  let path = "/a/b/c/";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    DEFAULT_SKIP,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["/a/b/c/", "a/b/c/", "b/c/", "c/"],
    Some(&[0, 1, 3, 5]),
    Some(&[7, 7, 7, 7]),
    Some(&[1, 1, 1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_start_of_char_reverse() -> Result<()> {
  let path = "a/b/c";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    DEFAULT_SKIP,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["a/b/c", "b/c", "c"],
    Some(&[0, 2, 4]),
    Some(&[5, 5, 5]),
    Some(&[1, 1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_start_of_char_end_of_delimiter_reverse() -> Result<()> {
  let path = "a/b/c/";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    DEFAULT_SKIP,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["a/b/c/", "b/c/", "c/"],
    Some(&[0, 2, 4]),
    Some(&[6, 6, 6]),
    Some(&[1, 1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_only_delimiter_reverse() -> Result<()> {
  let path = "/";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    DEFAULT_SKIP,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["/"],
    Some(&[0]),
    Some(&[1]),
    Some(&[1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_only_delimiters_reverse() -> Result<()> {
  let path = "//";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    DEFAULT_SKIP,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["//", "/"],
    Some(&[0, 1]),
    Some(&[2, 2]),
    Some(&[1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_end_of_delimiter_reverse_skip() -> Result<()> {
  let path = "/a/b/c/";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    1,
  )?;
  t.set_reader(path.into())?;
  let _ = crate::core::analysis::reader::StringReader::new(path);
  assert_token_stream_contents18(
    &mut t,
    &["/a/b/", "a/b/", "b/"],
    Some(&[0, 1, 3]),
    Some(&[5, 5, 5]),
    Some(&[1, 1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_start_of_char_reverse_skip() -> Result<()> {
  let path = "a/b/c";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    1,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["a/b/", "b/"],
    Some(&[0, 2]),
    Some(&[4, 4]),
    Some(&[1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_start_of_char_end_of_delimiter_reverse_skip() -> Result<()> {
  let path = "a/b/c/";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    1,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["a/b/", "b/"],
    Some(&[0, 2]),
    Some(&[4, 4]),
    Some(&[1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_only_delimiter_reverse_skip() -> Result<()> {
  let path = "/";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    1,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &[],
    Some(&[]),
    Some(&[]),
    Some(&[]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_only_delimiters_reverse_skip() -> Result<()> {
  let path = "//";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    1,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["/"],
    Some(&[0]),
    Some(&[1]),
    Some(&[1]),
    Some(path.encode_utf16().count() as i32),
  )
}

#[test]
fn test_reverse_skip2() -> Result<()> {
  let path = "/a/b/c/";
  let mut t = ReversePathHierarchyTokenizer::with_att(
    new_attribute_factory()?,
    DEFAULT_DELIMITER,
    DEFAULT_DELIMITER,
    2,
  )?;
  t.set_reader(path.into())?;
  assert_token_stream_contents18(
    &mut t,
    &["/a/", "a/"],
    Some(&[0, 1]),
    Some(&[3, 3]),
    Some(&[1, 1]),
    Some(path.encode_utf16().count() as i32),
  )
}

struct PathAnalyzer {
  stored_value: AnalyzerStoredValue,
  tokenizer: fn() -> Result<ReversePathHierarchyTokenizer>,
}
impl Analyzer for PathAnalyzer {
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tokenizer = (self.tokenizer)()?;
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(tokenizer)),
      None,
    ))
  }
  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}
crate::impl_analyzer_close!(PathAnalyzer);

// Check path tokenization on random strings.
#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(PathAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
    tokenizer: || {
      ReversePathHierarchyTokenizer::with_att(
        new_attribute_factory()?,
        DEFAULT_DELIMITER,
        DEFAULT_DELIMITER,
        DEFAULT_SKIP,
      )
    },
  });
  // TODO: properly support positionLengthAttribute
  check_random_data_with_options(
    &mut random(),
    &a,
    200 * random_multiplier(),
    20,
    false,
    false,
  )?;
  Arc::into_inner(a).expect("released analyzer").close()
}

// Use longer random paths to exercise the tokenizer across buffer boundaries.
#[test]
fn test_random_huge_strings() -> Result<()> {
  let mut rng = random();
  let a = Arc::new(PathAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
    tokenizer: || {
      ReversePathHierarchyTokenizer::with_att(
        new_attribute_factory()?,
        DEFAULT_DELIMITER,
        DEFAULT_DELIMITER,
        DEFAULT_SKIP,
      )
    },
  });
  // TODO: properly support positionLengthAttribute
  check_random_data_with_options(&mut rng, &a, 100 * random_multiplier(), 1027, false, false)?;
  Arc::into_inner(a).expect("released analyzer").close()
}

#[test]
fn test_tokenizer_via_analyzer_output() -> Result<()> {
  let analyzer = PathAnalyzer {
    stored_value: AnalyzerStoredValue::global(),
    tokenizer: ReversePathHierarchyTokenizer::new,
  };
  let mut rng = random();
  assert_analyzes_to6(&mut rng, &analyzer, "a/b/c", &["a/b/c", "b/c", "c"])?;
  assert_analyzes_to6(&mut rng, &analyzer, "a/b/c/", &["a/b/c/", "b/c/", "c/"])?;
  assert_analyzes_to6(
    &mut rng,
    &analyzer,
    "/a/b/c",
    &["/a/b/c", "a/b/c", "b/c", "c"],
  )?;
  assert_analyzes_to6(
    &mut rng,
    &analyzer,
    "/a/b/c/",
    &["/a/b/c/", "a/b/c/", "b/c/", "c/"],
  )?;
  Ok(())
}
