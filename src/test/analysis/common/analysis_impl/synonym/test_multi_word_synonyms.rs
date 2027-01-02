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
use crate::analysis::common::analysis_impl::synonym::synonym_filter_factory::SynonymFilterFactory;
use crate::core::analysis::reader::StringReader;
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_factory_test_case::token_filter_factory_with_loader;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_token_stream_contents12;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, WHITESPACE};
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::string_mock_resource_loader::StringMockResourceLoader;

#[allow(dead_code)] // for quick search
struct TestMultiWordSynonyms;
// The rule begins with "a b c", but the input diverges after "a". Replay the buffered prefix
// once, then return "e" once.
#[test]
fn test_multi_word_synonyms() -> Result<()> {
  let reader = StringReader::new("a e");
  let mut stream =
    MockTokenizer::with_default_max_token_length(random(), WHITESPACE.clone(), false);
  stream.set_reader(reader.into())?;
  let mut stream = token_filter_factory_with_loader(
    SynonymFilterFactory::new,
    &StringMockResourceLoader::new("a b c,d"),
    &["synonyms", "synonyms.txt"],
  )?
  .create(stream);
  assert_token_stream_contents12(&mut stream, &["a", "e"])
}
