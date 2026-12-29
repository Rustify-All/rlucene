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
//! Codecs customize the encoding and structure of an index.
//!
//! A [`Codec`] selects the format used to store each kind of index data.
//!
//! | Index data | Format |
//! | --- | --- |
//! | Postings lists | [`postings_format::PostingsFormat`] |
//! | Doc values | [`doc_values_format::DocValuesFormat`] |
//! | Stored fields | [`stored_fields_format::StoredFieldsFormat`] |
//! | Term vectors | [`term_vectors_format::TermVectorsFormat`] |
//! | Points | [`points_format::PointsFormat`] |
//! | Field metadata | [`field_infos_format::FieldInfosFormat`] |
//! | Segment metadata | [`segment_info_format::SegmentInfoFormat`] |
//! | Norms | [`norms_format::NormsFormat`] |
//! | Compound files | [`compound_format::CompoundFormat`] |
//! | Live documents | [`live_docs_format::LiveDocsFormat`] |
//! | Numeric vectors | [`knn_vectors_format::KnnVectorsFormat`] |
//!
//! See the [additional codecs](crate::codec) for concrete implementations beyond
//! Lucene's standard index format.
//!
//! # Selecting formats
//!
//! Implement [`Codec`] and choose the associated type for each format. The
//! name returned by [`Codec::get_name`] identifies the codec in the index.
//! Reading a segment requires [`codec::for_name`] to resolve that name to
//! a [`Codecs`] variant. Implementing the trait alone does not register a name.
//!
//! To customize postings alone, keep the other formats and supply a postings
//! format that selects an encoding for each field with
//! `get_postings_format_for_field`. The corresponding doc values selector is
//! `get_doc_values_format_for_field`. See [`lucene101_codec::Lucene101Codec`]
//! and [`perfield`] for examples.

pub mod block_term_state;
pub mod codec;
pub mod codec_formats;
pub mod codec_util;
pub mod competitive_impact_accumulator;
pub mod compound_directory;
pub mod compound_format;
pub mod compression;
pub mod doc_values_consumer;
pub mod doc_values_format;
pub mod doc_values_producer;
pub mod dummy;
pub mod field_infos_format;
pub mod fields_consumer;
pub mod fields_producer;
pub mod hnsw;
pub mod knn_field_vectors_writer;
pub mod knn_vectors_format;
pub mod knn_vectors_formats;
pub mod knn_vectors_reader;
pub mod knn_vectors_writer;
pub mod live_docs_format;
pub mod lucene101;
pub mod lucene101_codec;
pub mod lucene90;
pub mod lucene90_live_docs_format;
pub mod lucene94;
pub mod lucene95;
pub mod lucene99;
pub mod mutable_point_tree;
pub mod norms_consumer;
pub mod norms_format;
pub mod norms_producer;
pub mod off_heap_vector_values;
pub mod perfield;
pub mod points_format;
pub mod points_reader;
pub mod points_writer;
pub mod postings_format;
pub mod postings_reader_base;
pub mod postings_writer_base;
mod push_postings_writer_base;
pub mod segment_info_format;
pub mod simple_text_live_docs_format;
pub mod stored_fields_format;
pub mod stored_fields_reader;
pub mod stored_fields_writer;
pub mod term_vectors_format;
pub mod term_vectors_reader;
pub mod term_vectors_writer;

pub use codec::*;
pub use codec_formats::*;
pub use codec_util::*;
pub use compound_format::*;
pub use knn_vectors_formats::*;
pub use lucene90::*;
