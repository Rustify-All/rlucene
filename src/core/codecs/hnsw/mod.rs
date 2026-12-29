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
//! Storage and scoring of vectors in flat files for HNSW.
//!
//! Separating these operations lets an HNSW format change how it stores or scores
//! vectors with few changes to the graph implementation. Examples include
//! [`DefaultFlatVectorScorer`](default_flat_vector_scorer::DefaultFlatVectorScorer)
//! and [`Lucene99ScalarQuantizedVectorScorer`](super::lucene99::lucene99_scalar_quantized_vector_scorer::Lucene99ScalarQuantizedVectorScorer)
//! for scoring, and [`Lucene99FlatVectorsFormat`](super::lucene99::lucene99_flat_vectors_format::Lucene99FlatVectorsFormat)
//! and [`Lucene99ScalarQuantizedVectorsFormat`](super::lucene99::lucene99_scalar_quantized_vectors_format::Lucene99ScalarQuantizedVectorsFormat)
//! for storage.

pub mod default_flat_vector_scorer;
pub mod flat_field_vectors_writer;
pub mod flat_vector_scorer_util;
pub mod flat_vectors_format;
pub mod flat_vectors_reader;
pub mod flat_vectors_scorer;
pub mod flat_vectors_writer;
pub mod hnsw_graph_provider;
