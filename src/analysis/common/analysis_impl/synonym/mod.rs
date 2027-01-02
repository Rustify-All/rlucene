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
//! Build synonym maps from text rules and apply them to token streams. Use
//! [`SynonymGraphFilter`](synonym_graph_filter::SynonymGraphFilter) for multi-token alternatives.
//! The [`word2vec`] module derives similar terms from a vector model.
pub mod solr_synonym_parser;
mod synonym_config;
pub mod synonym_filter;
pub mod synonym_filter_factory;
pub mod synonym_graph_filter;
pub mod synonym_graph_filter_factory;
pub mod synonym_map;
pub mod word2vec;
pub mod wordnet_synonym_parser;
