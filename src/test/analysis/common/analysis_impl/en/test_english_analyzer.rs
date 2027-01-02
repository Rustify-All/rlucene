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
use crate::analysis::common::analysis_impl::en::english_analyzer::EnglishAnalyzer;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to6, check_one_term, check_random_data,
};
use crate::test_framework::core::util::lucene_test_case::{random, random_multiplier};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestEnglishAnalyzer;

#[test]
fn test_resources_available() -> Result<()> {
  EnglishAnalyzer::new().close()
}
#[test]
fn test_basics() -> Result<()> {
  let mut a = EnglishAnalyzer::new();
  // Stemming
  check_one_term(&mut random(), &a, "books", "book")?;
  check_one_term(&mut random(), &a, "book", "book")?;
  // Stopword
  assert_analyzes_to6(&mut random(), &a, "the", &[])?;
  // Possessive removal
  check_one_term(&mut random(), &a, "steven's", "steven")?;
  check_one_term(&mut random(), &a, "steven\u{2019}s", "steven")?;
  check_one_term(&mut random(), &a, "steven\u{FF07}s", "steven")?;
  a.close()
}
#[test]
fn test_exclude() -> Result<()> {
  let mut exclusion_set = CharArraySet::new(false);
  exclusion_set.add_str("books");
  let mut a = EnglishAnalyzer::with_stem_exclusion_set(
    EnglishAnalyzer::get_default_stop_set().clone(),
    exclusion_set,
  );
  check_one_term(&mut random(), &a, "books", "books")?;
  check_one_term(&mut random(), &a, "book", "book")?;
  a.close()
}
#[test]
fn test_random_strings() -> Result<()> {
  let a = Arc::new(EnglishAnalyzer::new());
  check_random_data(&mut random(), &a, 200 * random_multiplier(), 20)?;
  Arc::into_inner(a).expect("released analyzer").close()
}
