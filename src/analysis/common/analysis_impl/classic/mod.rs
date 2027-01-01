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
//! Grammar-based analysis for indexes that use Lucene's pre-3.1 standard analysis rules.
//!
//! [`ClassicTokenizer`](classic_tokenizer::ClassicTokenizer) recognizes host names, email
//! addresses and product numbers. [`ClassicAnalyzer`](classic_analyzer::ClassicAnalyzer) also
//! strips possessive suffixes and acronym dots, lowercases terms and removes stop words.
//!
//! For Unicode word boundaries, see
//! [`StandardTokenizer`](crate::core::analysis::standard::standard_tokenizer::StandardTokenizer).
pub mod classic_analyzer;
pub mod classic_filter;
pub mod classic_filter_factory;
pub mod classic_tokenizer;
pub mod classic_tokenizer_factory;
mod classic_tokenizer_impl;
