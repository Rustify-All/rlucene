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
//! Ranking models for Lucene searches. Use a built-in model or implement the
//! [`Similarity`](similarities::Similarity) trait to define a ranking function.
//!
//! # Ranking methods
//!
//! [`BM25Similarity`](bm25_similarity::BM25Similarity) implements the optimized
//! Okapi BM25 model. [`ClassicSimilarity`](classic_similarity::ClassicSimilarity)
//! is Lucene's original scoring function, based on the
//! [vector space model](https://en.wikipedia.org/wiki/Vector_space_model).
//! See [`TFIDFSimilarity`](tf_idf_similarity::TFIDFSimilarity) for details.
//!
//! Other approaches to ranking include Amati and van Rijsbergen's divergence
//! from randomness (DFR), Clinchant and Gaussier's information-based models,
//! the two language models of Zhai and Lafferty, and divergence from
//! independence as described in Dinçer's “IRRA at TREC 2012”. These are
//! examples of models one could implement with the scoring traits.
//!
//! # Changing the similarity
//!
//! Choose compatible similarities **before both indexing and searching**.
//! Existing norms keep their original encoding. Changing how lengths are
//! encoded requires reindexing if the new model expects a different encoding.
//! For example, applications that treat short and long documents alike can set
//! BM25's `b` parameter to zero.
//!
//! Pass the similarity to the writer when indexing, for example with
//! [`IndexWriter::add_document_with_similarity`](crate::core::index::index_writer::IndexWriter::add_document_with_similarity).
//! [`IndexSearcher::set_similarity`](super::index_searcher::IndexSearcher::set_similarity)
//! replaces the searcher's similarity with another value of the same type.
//! Construct a new searcher to change the concrete type.
//!
//! ## Tuning BM25
//!
//! [`BM25Similarity::with_k1_b`](bm25_similarity::BM25Similarity::with_k1_b) takes two parameters.
//!
//! * `k1` controls term frequency saturation. It must be finite and nonnegative
//!   and defaults to `1.2`. With zero, a positive frequency contributes the
//!   query boost times IDF, independent of field length. Larger values give term
//!   frequency more influence.
//! * `b` controls the effect of document length on term frequency. It must be in
//!   `0..=1` and defaults to `0.75`. Zero disables length normalization.
//!
//! ## Extending a model
//!
//! Implement [`similarities::Similarity`] to compute collection statistics and
//! [`similarities::SimScorer`] to score individual documents. A model can
//! delegate parts of its formula to separate components. For example, a DFR
//! model can combine a basic randomness model, an after-effect and a length
//! normalization. This lets you vary just the basic model. Compare performance
//! with the specialized computations in `ClassicSimilarity` and `BM25Similarity`.

pub mod bm25_similarity;
pub mod classic_similarity;
pub mod per_field_similarity_wrapper;
pub mod raw_tf_similarity;
pub mod similarities;
pub mod similarity_base;
pub mod tf_idf_similarity;
