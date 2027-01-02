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
use crate::analysis::common::analysis_impl::miscellaneous::date_recognizer_filter_factory::DateRecognizerFilterFactory;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use std::collections::HashMap;

#[allow(dead_code)] // for quick search
struct TestDateRecognizerFilterFactory;

// Locale tags use a hyphen between language and region. An underscore is invalid.
#[test]
fn test_bad_language_tag_throws_exception() -> Result<()> {
  let mut args = HashMap::from([(
    DateRecognizerFilterFactory::LOCALE.to_owned(),
    "en_US".to_owned(),
  )]);
  let e = DateRecognizerFilterFactory::new(&mut args).expect_err("bad language tag");
  assert!(matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)));
  Ok(())
}
#[test]
fn test_good_locale_parses_well() -> Result<()> {
  let mut args = HashMap::from([(
    DateRecognizerFilterFactory::LOCALE.to_owned(),
    "en-US".to_owned(),
  )]);
  DateRecognizerFilterFactory::new(&mut args)?;
  Ok(())
}
