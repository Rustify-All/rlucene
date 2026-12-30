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
//! BlockTree terms dictionary.
//!
//! Blocks group terms and child pointers by prefix. A per-field finite-state
//! transducer (FST) maps prefixes to blocks. The reader accesses the FST
//! bytes through the shared `.tip` input at the field's recorded offset.
//! A custom [`PostingsWriterBase`](crate::core::codecs::postings_writer_base::PostingsWriterBase)
//! implementation can supply the postings.
//!
//! See [`Lucene90BlockTreeTermsWriter`](lucene90_block_tree_terms_writer::Lucene90BlockTreeTermsWriter)
//! for the file format.

mod compression_algorithm;
pub mod field_reader;
pub(crate) mod floor_data;
pub(crate) mod intersect_terms_enum;
pub(crate) mod intersect_terms_enum_frame;
pub mod lucene90_block_tree_terms_reader;
pub mod lucene90_block_tree_terms_writer;
pub mod segment_terms_enum;
pub(crate) mod segment_terms_enum_frame;
pub mod stats;
