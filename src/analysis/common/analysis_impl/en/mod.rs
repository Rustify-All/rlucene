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
//! English stemming and shared word-list configuration. The Porter filter expects lowercase terms
//! and honors the keyword attribute.
pub mod abstract_words_file_filter_factory;
pub mod english_analyzer;
pub mod english_minimal_stem_filter;
pub mod english_minimal_stem_filter_factory;
mod english_minimal_stemmer;
pub mod english_possessive_filter;
pub mod english_possessive_filter_factory;
mod k_stem_data1;
mod k_stem_data2;
mod k_stem_data3;
mod k_stem_data4;
mod k_stem_data5;
mod k_stem_data6;
mod k_stem_data7;
mod k_stem_data8;
pub mod k_stem_filter;
pub mod k_stem_filter_factory;
mod k_stemmer;
pub mod porter_stem_filter;
pub mod porter_stem_filter_factory;
pub mod porter_stemmer;
