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
//! Fast, general-purpose, grammar-based text analysis.
//!
//! [`StandardTokenizer`](standard_tokenizer::StandardTokenizer) implements
//! the word break rules of Unicode Text Segmentation, specified in
//! [Unicode Standard Annex #29](https://unicode.org/reports/tr29/).
//! It splits URLs and email addresses according to those rules.
//! To preserve each URL or email address as a single token, use a tokenizer
//! that recognizes those patterns before applying word breaks.
//!
//! [`StandardAnalyzer`](standard_analyzer::StandardAnalyzer) chains this
//! tokenizer with `LowerCaseFilter` and `StopFilter`.

pub mod standard_analyzer;
pub mod standard_tokenizer;
pub mod standard_tokenizer_factory;
pub mod standard_tokenizer_impl;
