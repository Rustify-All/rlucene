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
pub(crate) mod standard;
mod test_analyzer_wrapper;
mod test_character_utils;
pub(crate) mod test_delegating_analyzer_wrapper;
mod test_graph_token_filter;
mod test_graph_tokenizers;
mod test_token;
mod test_whitespace_analyzer;
pub(crate) mod token_attributes;

mod test_caching_token_filter;
mod test_char_array_map;
mod test_char_array_set;
pub(crate) mod test_char_filter;
mod test_mock_analyzer;
mod test_mock_char_filter;
mod test_mock_synonym_filter;
mod test_reusable_string_reader;
mod test_stop_filter;
