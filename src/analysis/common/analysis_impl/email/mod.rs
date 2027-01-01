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
//! Unicode word segmentation with URL and email recognition.
//!
//! [`UAX29URLEmailTokenizer`](uax29_url_email_tokenizer::UAX29URLEmailTokenizer) extends the word
//! break rules of [Unicode Standard Annex #29](https://www.unicode.org/reports/tr29/) to keep
//! URLs and email addresses together.
//! [`UAX29URLEmailAnalyzer`](uax29_url_email_analyzer::UAX29URLEmailAnalyzer) lowercases the
//! resulting tokens and removes stop words.
pub mod uax29_url_email_analyzer;
pub mod uax29_url_email_tokenizer;
pub mod uax29_url_email_tokenizer_factory;
mod uax29_url_email_tokenizer_impl;
