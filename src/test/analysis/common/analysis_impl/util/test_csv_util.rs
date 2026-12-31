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
//! Check CSV quoting for embedded quotes, commas and combinations of the two.
use crate::analysis::common::analysis_impl::util::csv_util::CSVUtil;

#[allow(dead_code)] // for quick search
struct TestCSVUtil;

#[test]
fn test_quote_escape_quotes() {
  let input = "\"Let It Be\" is a song and album by the The Beatles.";
  let expected_output = input.replace('"', "\"\"");
  impl_test_quote_escape(input, &expected_output);
}

#[test]
fn test_quote_escape_comma() {
  let input = "To be, or not to be ...";
  let expected_output = format!("\"{input}\"");
  impl_test_quote_escape(input, &expected_output);
}

#[test]
fn test_quote_escape_quotes_and_comma() {
  let input = "\"To be, or not to be ...\" is a well-known phrase from Shakespeare's Hamlet.";
  let expected_output = format!("\"{}\"", input.replace('"', "\"\""));
  impl_test_quote_escape(input, &expected_output);
}

fn impl_test_quote_escape(input: &str, expected_output: &str) {
  let actual_output = CSVUtil::quote_escape(input);
  assert_eq!(expected_output, actual_output);
}
