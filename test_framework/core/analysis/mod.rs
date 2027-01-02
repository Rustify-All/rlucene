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
//! Support for testing analysis components.
//!
//! * The helpers in [`base_token_stream_test_case`] contain many assertions to
//!   catch analysis bugs. Use them especially with `MockAnalyzer` or `MockTokenizer`.
//! * `MockTokenizer` can stand in for whitespace, simple and keyword tokenizers.
//!   Wrap it in the token filter under test to benefit from its extra checks.
//! * `MockAnalyzer` uses `MockTokenizer` for additional verification. Use it when
//!   testing consumers of token streams such as query parsers and analyzer wrappers.

pub mod base_token_stream_factory_test_case;
pub mod base_token_stream_test_case;
pub mod canned_binary_token_stream;
pub mod canned_token_stream;
pub mod char_filter;
pub mod cranky_token_filter;
pub(crate) mod lookahead_token_filter;
pub mod mock_analyzer;
pub mod mock_bytes_analyzer;
pub mod mock_char_filter;
pub mod mock_fixed_length_payload_filter;
pub mod mock_graph_token_filter;
pub mod mock_lower_case_filter;
pub mod mock_payload_analyzer;
pub(crate) mod mock_reader_wrapper;
pub mod mock_synonym_analyzer;
pub mod mock_synonym_filter;
pub mod mock_token_filter;
pub mod mock_tokenizer;
pub mod mock_variable_length_payload_filter;
pub mod simple_payload_filter;
pub mod standard;
pub mod token;
pub mod vocabulary_assert;
