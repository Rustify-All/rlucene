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
//! Expand individual tokens using neighbors in a trained Word2Vec model.
//! [`Dl4jModelReader`](dl4j_model_reader::Dl4jModelReader) loads the vectors, and
//! [`Word2VecSynonymProvider`](word2vec_synonym_provider::Word2VecSynonymProvider) searches a
//! graph built over them.
pub mod dl4j_model_reader;
pub mod term_and_boost;
pub mod word2vec_model;
pub mod word2vec_synonym_filter;
pub mod word2vec_synonym_filter_factory;
pub mod word2vec_synonym_provider;
pub mod word2vec_synonym_provider_factory;
