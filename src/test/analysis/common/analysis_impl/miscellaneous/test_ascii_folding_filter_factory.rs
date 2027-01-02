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
use crate::analysis::common::analysis_impl::miscellaneous::ascii_folding_filter_factory::ASCIIFoldingFilterFactory;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::token::with_range;
use std::collections::HashMap;

#[allow(dead_code)] // for quick search
struct TestAsciiFoldingFilterFactory;

#[test]
fn test_multi_term_analysis() -> Result<()> {
  let factory = ASCIIFoldingFilterFactory::new(&mut HashMap::new())?;
  let stream = CannedTokenStream::new(vec![with_range(Some("Été"), 0, 3)?]);
  let mut stream = factory.create(stream);
  assert_token_stream_contents12(&mut stream, &["Ete"])?;
  let stream = CannedTokenStream::new(vec![with_range(Some("Été"), 0, 3)?]);
  let mut stream = factory.normalize(stream);
  assert_token_stream_contents12(&mut stream, &["Ete"])?;
  // preserveOriginal adds a second token during analysis. Multi-term normalization must still
  // produce just the folded term.
  let factory = ASCIIFoldingFilterFactory::new(&mut HashMap::from([(
    "preserveOriginal".to_owned(),
    "true".to_owned(),
  )]))?;
  let stream = CannedTokenStream::new(vec![with_range(Some("Été"), 0, 3)?]);
  let mut stream = factory.create(stream);
  assert_token_stream_contents12(&mut stream, &["Ete", "Été"])?;
  let stream = CannedTokenStream::new(vec![with_range(Some("Été"), 0, 3)?]);
  let mut stream = factory.normalize(stream);
  assert_token_stream_contents12(&mut stream, &["Ete"])
}
