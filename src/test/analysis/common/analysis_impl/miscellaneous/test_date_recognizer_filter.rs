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
use crate::analysis::common::analysis_impl::miscellaneous::date_recognizer_filter::DateRecognizerFilter;
use crate::analysis::common::analysis_impl::miscellaneous::date_recognizer_filter_factory::DateRecognizerFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;

#[allow(dead_code)] // for quick search
struct TestDateRecognizerFilter;

// The slashes delimit the numeric fields, so MM also accepts the single-digit month in both
// dates.
#[test]
fn test() -> Result<()> {
  let test =
    "The red fox jumped over the lazy dogs on 7/11/2006 The dogs finally reacted on 7/12/2006";
  let date_format = DateRecognizerFilterFactory::get_data_format("en", Some("MM/dd/yyyy"))?;
  let mut tokenizer =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  tokenizer.set_reader(test.into())?;
  let mut ts = DateRecognizerFilter::with_date_format(tokenizer, date_format);
  ts.reset()?;
  let mut count = 0;
  while ts.increment_token()? {
    count += 1
  }
  ts.end()?;
  assert_eq!(2, count);
  ts.close()
}
