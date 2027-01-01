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
//! Tests for Unicode word, URL and email analysis. The tokenizer tests inspect the original text
//! and types. The analyzer tests also exercise lowercasing and stop word removal.
pub(crate) mod test_uax29_url_email_analyzer;
pub(crate) mod test_uax29_url_email_tokenizer;
pub(crate) mod test_uax29_url_email_tokenizer_factory;
