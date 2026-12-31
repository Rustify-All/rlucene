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
use crate::analysis::common::analysis_impl::core::type_token_filter::TypeTokenFilter;
use crate::core::analysis::filtering_token_filter::FilteringTokenFilter;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::standard::standard_tokenizer::StandardTokenizer;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::attribute_source::AttributeSource;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_token_stream_contents12, new_attribute_factory,
};
use crate::test_framework::core::util::english::English;
use std::collections::HashSet;
use std::fmt::Write;

#[allow(dead_code)] // for quick search
struct TestTypeTokenFilter;

#[test]
fn test_type_filter() -> Result<()> {
  let reader = StringReader::new("121 is palindrome, while 123 is not");
  let stop_types = HashSet::from(["<NUM>".to_owned()]);
  let mut input = StandardTokenizer::with_att(new_attribute_factory()?);
  input.set_reader(reader.into())?;
  let mut stream = TypeTokenFilter::new(input, stop_types);
  assert_token_stream_contents12(&mut stream, &["is", "palindrome", "while", "is", "not"])
}

// Keep every third token and check that the removed numbers still count toward its position
// increment.
#[test]
fn test_stop_positons() -> Result<()> {
  let mut sb = String::new();
  for i in 10..20 {
    if i % 3 != 0 {
      write!(sb, "{i} ")?;
    } else {
      let w = English::int_to_english(i);
      write!(sb, "{} ", w.trim())?;
    }
  }
  log(&sb);
  let stop_types = ["<NUM>".to_owned()];
  let stop_set = HashSet::from(stop_types);
  // With increments.
  let reader = StringReader::new(sb);
  let mut input = StandardTokenizer::new()?;
  input.set_reader(reader.into())?;
  let mut type_token_filter = TypeTokenFilter::new(input, stop_set);
  test_positons(&mut type_token_filter)
}

fn test_positons(
  stpf: &mut FilteringTokenFilter<StandardTokenizer, TypeTokenFilter>,
) -> Result<()> {
  stpf.reset()?;
  while stpf.increment_token()? {
    let atts = stpf.get_attribute_source();
    log(&format!(
      "Token: {atts}: {} - {}",
      atts.type_()?,
      atts.get_position_increment()?
    ));
    assert_eq!(
      atts.get_position_increment()?,
      3,
      "if position increment is enabled the positionIncrementAttribute value should be 3, otherwise 1"
    );
  }
  stpf.end()?;
  stpf.close()
}

#[test]
fn test_type_filter_whitelist() -> Result<()> {
  let reader = StringReader::new("121 is palindrome, while 123 is not");
  let stop_types = HashSet::from(["<NUM>".to_owned()]);
  let mut input = StandardTokenizer::with_att(new_attribute_factory()?);
  input.set_reader(reader.into())?;
  let mut stream = TypeTokenFilter::with_white_list(input, stop_types, true);
  assert_token_stream_contents12(&mut stream, &["121", "123"])
}

// Print the token diagnostics only when verbose test logging is enabled.
fn log(s: &str) {
  if cfg!(feature = "test_log_verbose") {
    println!("{s}");
  }
}
