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
use crate::analysis::common::analysis_impl::charfilter::mapping_char_filter_factory::MappingCharFilterFactory;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::char_filter_factory;

#[allow(dead_code)] // for quick search
struct TestMappingCharFilterFactory;

#[test]
fn test_parse_string() -> Result<()> {
  let f = char_filter_factory(MappingCharFilterFactory::new, &[])?;
  assert!(matches!(
    f.parse_string("\\").unwrap_err().kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert_eq!(
    String::from_utf16(&f.parse_string("\\\\\\\"\\n\\t\\r\\b\\f")?).unwrap(),
    "\\\"\n\t\r\u{8}\u{c}"
  );
  assert_eq!(
    String::from_utf16(&f.parse_string("\\u0041")?).unwrap(),
    "A"
  );
  assert_eq!(
    String::from_utf16(&f.parse_string("\\u0041\\u0042")?).unwrap(),
    "AB"
  );
  assert!(matches!(
    f.parse_string("\\u000").unwrap_err().kind(),
    LuceneErrorKind::IllegalArgument(_)
  ));
  assert!(matches!(
    // The fourth digit is present but is not hexadecimal.
    f.parse_string("\\u123x").unwrap_err().kind(),
    LuceneErrorKind::NumberFormat(_)
  ));
  Ok(())
}

// Reject unknown factory arguments instead of silently ignoring them.
#[test]
fn test_bogus_arguments() {
  let e =
    char_filter_factory(MappingCharFilterFactory::new, &["bogusArg", "bogusValue"]).unwrap_err();
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));
  assert!(e.to_string().contains("Unknown parameters"));
}
