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
//! Maintaining and accessing indexes.
//!
//! # Index APIs
//!
//! ## Writing
//!
//! [`IndexWriter`](index_writer::IndexWriter) creates an index and adds, updates
//! and deletes documents. A shared writer coordinates concurrent updates.
//! A write lock allows one writer per index. [`IndexWriterConfig`](index_writer_config::IndexWriterConfig)
//! determines whether opening the writer creates a new index or opens an
//! existing one for writing. A [`Directory`](crate::core::store::directory::Directory)
//! usually represents a local filesystem directory, but it can also represent
//! other storage such as memory.
//!
//! ## Reading
//!
//! [`IndexReader`](index_reader::IndexReader) provides access to index data for
//! search. Many thread-safe readers can [open](directory_reader::open) an index
//! concurrently with one writer or with no writer. Each reader sees a consistent
//! snapshot. To see later writes, explicitly refresh the reader with
//! [`directory_reader::open_if_changed`].
//!
//! ## Segments and document IDs
//!
//! An index consists of segments. Each segment is a complete searchable index
//! over a subset of the documents. The writer creates new segments and flushes
//! them to the directory. Segment data is immutable. Updates and deletions are
//! recorded separately. Over time the writer merges groups of small segments
//! into larger ones to keep searches efficient and reclaim space occupied by
//! deleted or superseded documents.
//!
//! A document contains fields of various kinds and has a 32-bit document ID.
//! High-level APIs use global IDs. APIs operating on a single segment through
//! a [`LeafReader`](leaf_reader::LeafReader) use segment-local IDs. Add the
//! segment's document base to a local ID to obtain the global ID.
//!
//! Local IDs run from zero up to, but excluding, `max_doc`. Deleted documents
//! keep their IDs until a merge, which assigns new sequential IDs to the
//! surviving documents. **Never persist these IDs as application identifiers
//! or expose them outside Lucene.**
//!
//! # Field types
//!
//! * **Postings** form the inverted index. A term dictionary and postings lists
//!   map a [`Term`](term::Term), roughly a word or token, to the ordered list of
//!   documents containing it. Codecs can store impacts alongside postings to
//!   skip low-scoring documents during search. Recovering all terms for one
//!   document from postings alone requires scanning the index.
//! * **Stored fields** provide efficient lookup in the other direction. Given
//!   a document ID, the searcher can use a `StoredFieldVisitor` to retrieve
//!   values such as strings and numbers. A document's stored values are grouped
//!   together in a block and encoded as bytes.
//! * **Doc values** use a column-oriented layout. Think of documents as rows
//!   and fields as columns. Values for a field share one data structure for
//!   fast sequential access by document ID. This is useful for sorting by value
//!   and faceting. For efficient filtering, prefer an indexed representation.
//! * **Points** use a k-d tree for numeric data. Efficient one-dimensional and
//!   multidimensional implementations support numeric ranges, intervals and
//!   geospatial queries.
//!
//! # Postings APIs
//!
//! ## Fields and terms
//!
//! [`Fields`](fields::Fields) enumerates indexed fields, for example those
//! provided by a segment's fields producer, or term vectors for a specific
//! document. A leaf reader also provides direct access to a named field via
//! `terms`. Each [`Terms`](terms::Terms) dictionary exposes field metadata,
//! statistics and an iterator over its terms.
//!
//! ```rust
//! use rlucene::core::index::{
//!     fields::Fields, index_reader::IndexReader, term_vectors::TermVectors, terms::Terms,
//! };
//! use rlucene::core::util::{error::lucene_error::Result, iterator::IteratorExt};
//!
//! fn list_fields(fields: &impl Fields) -> Result<()> {
//!     let mut names = fields.iterator()?;
//!     while let Some(name) = names.next()? {
//!         if let Some(terms) = fields.terms(name)? {
//!             println!("{name} positions={} offsets={} payloads={}",
//!                      terms.has_positions(), terms.has_offsets(), terms.has_payloads());
//!         }
//!     }
//!     Ok(())
//! }
//!
//! fn list_vectors(reader: &impl IndexReader, doc: i32) -> Result<()> {
//!     if let Some(fields) = reader.term_vectors()?.get(doc)? {
//!         list_fields(&fields)?;
//!     }
//!     Ok(())
//! }
//! ```
//!
//! ## Documents and positions
//!
//! [`TermsEnum`](terms_enum::TermsEnum) iterates or seeks within a field's
//! dictionary. It provides statistics for the current term and access to the
//! documents and positions where the term occurs.
//!
//! [`PostingsEnum`](postings_enum::PostingsEnum) extends the document ID iterator
//! with the term frequency in each document. Request `POSITIONS` to enumerate
//! occurrences. The flags passed to `postings_with_flags` also control access to
//! offsets and payloads at each position, where indexed.
//!
//! ```rust
//! use rlucene::core::index::{
//!     BytesRef, postings_enum::{PostingsEnum, OFFSETS, PAYLOADS, POSITIONS},
//!     terms::Terms, terms_enum::TermsEnum,
//! };
//! use rlucene::core::search::doc_id_set_iterator::{DocIdSetIterator, NO_MORE_DOCS};
//! use rlucene::core::util::{bytes_ref_iterator::BytesRefIterator, error::lucene_error::Result};
//!
//! fn inspect(terms: &impl Terms) -> Result<()> {
//!     let mut cursor = terms.iterator()?;
//!     while cursor.next()?.is_some() {
//!         let _term = cursor.term()?;
//!     }
//!
//!     if cursor.seek_exact(&BytesRef::<Vec<u8>>::from_string("foobar"))? {
//!         println!("document frequency = {}", cursor.doc_freq()?);
//!         let mut docs = cursor.postings(None)?;
//!         loop {
//!             let doc = docs.next_doc()?;
//!             if doc == NO_MORE_DOCS { break; }
//!             println!("{doc} frequency = {}", docs.freq()?);
//!         }
//!         if !terms.has_positions() && !terms.has_offsets() { return Ok(()); }
//!         let flags = if terms.has_payloads() || terms.has_offsets() {
//!             PAYLOADS | OFFSETS
//!         } else {
//!             POSITIONS
//!         };
//!         let mut postings = cursor.postings_with_flags(None, i32::from(flags))?;
//!         loop {
//!             let doc = postings.next_doc()?;
//!             if doc == NO_MORE_DOCS { break; }
//!             for _ in 0..postings.freq()? {
//!                 let position = postings.next_position()?;
//!                 let start = postings.start_offset()?;
//!                 let end = postings.end_offset()?;
//!                 let payload = postings.get_payload()?;
//!                 println!("{doc} {position} {start}..{end} payload present = {}", payload.is_some());
//!             }
//!         }
//!     }
//!     Ok(())
//! }
//! ```
//!
//! # Index statistics
//!
//! ## Terms
//!
//! `TermsEnum::doc_freq` counts documents containing the term at least once and
//! is always available for indexed terms. `total_term_freq` counts occurrences
//! across documents. Both include deleted documents until a merge removes them.
//!
//! ## Fields
//!
//! Field statistics also include deleted documents until they are merged away.
//!
//! * `Terms::size` counts distinct terms, even those found only in deleted
//!   documents. It returns `-1` when the count is unavailable, for example when
//!   `MultiTerms` cannot compute it efficiently.
//! * `get_doc_count` counts documents containing at least one term for the field.
//!   It is the field-level counterpart of `doc_freq`.
//! * `get_sum_doc_freq` counts postings, or term-document pairs, by summing
//!   document frequencies across terms.
//! * `get_sum_total_term_freq` counts tokens by summing total term frequencies.
//!
//! ## Segments
//!
//! `IndexReader::max_doc` includes deleted documents, `num_docs` counts live
//! documents and `num_deleted_docs` counts deleted documents. `Fields::size`
//! counts indexed fields, or returns `-1` when the count is unknown.
//!
//! ## Documents
//!
//! At indexing time, a similarity's `compute_norm` can encode some statistics
//! from [`FieldInvertState`](field_invert_state::FieldInvertState) in a field's
//! per-document norm. The encoding may lose precision.
//!
//! * `get_length` sums term frequencies on the token-stream path. A token can
//!   contribute more than one occurrence regardless of its position increment.
//!   The direct binary path currently increments length twice for one term.
//! * `num_overlap` counts tokens with a zero position increment. Subtract it to
//!   discount artificial tokens such as synonyms when computing field length.
//! * `position` starts at -1 and includes token increments and the final
//!   increment published by `TokenStream::end`. Analyzed values also advance
//!   by the analyzer’s position gap to prepare for the next value.
//! * `get_offset` accumulates the final offsets reported at the end of each
//!   stream and the offset gap applied after each analyzed value.
//! * `get_unique_term_count` counts distinct terms in the field in this document.
//! * `get_max_term_frequency` is the highest frequency of any of those terms.
//!
//! Applications can store additional statistics as doc values and retrieve them
//! through `LeafReader::get_numeric_doc_values`.

pub(crate) mod buffered_updates;
pub mod bytes_ref;
pub use bytes_ref::*;
pub mod bytes_ref_builder;
pub use bytes_ref_builder::*;
pub(crate) mod approximate_priority_queue;
pub mod automaton_terms_enum;
pub mod base_composite_reader;
pub mod base_terms_enum;
pub mod binary_doc_values;
pub(crate) mod binary_doc_values_field_updates;
pub(crate) mod binary_doc_values_writer;
mod buffered_updates_stream;
pub(crate) mod byte_slice_pool;
pub(crate) mod byte_slice_reader;
pub mod byte_vector_values;
pub(crate) mod caching_merge_context;
pub mod check_index;
pub mod codec_reader;
pub mod composite_reader;
pub mod composite_reader_context;
pub(crate) mod concurrent_approximate_priority_queue;
pub mod concurrent_merge_scheduler;
pub mod directory_reader;
pub mod doc_id_merger;
pub mod doc_values;
pub(crate) mod doc_values_field_updates;
pub mod doc_values_iterator;
pub(crate) mod doc_values_leaf_reader;
pub mod doc_values_skip_index_type;
pub mod doc_values_skipper;
pub mod doc_values_type;
pub mod doc_values_update;
pub(crate) mod doc_values_writer;
pub mod docs_with_field_set;
mod documents_writer;
pub(crate) mod documents_writer_delete_queue;
pub(crate) mod documents_writer_flush_control;
mod documents_writer_flush_queue;
pub(crate) mod documents_writer_per_thread;
pub(crate) mod documents_writer_per_thread_pool;
pub(crate) mod documents_writer_stall_control;
pub mod dummy;
pub mod empty_doc_values_producer;
pub mod field_info;
pub mod field_infos;
pub mod field_invert_state;
pub mod field_term_iterator;
pub(crate) mod field_updates_buffer;
pub mod fields;
pub mod filter_codec_reader;
pub mod filter_directory_reader;
pub mod filter_leaf_reader;
mod filter_merge_policy;
pub mod filter_numeric_doc_values;
pub mod filtered_terms_enum;
pub mod float_vector_values;
pub mod flush_by_ram_or_counts_policy;
pub(crate) mod flush_policy;
mod freq_prox_fields;
pub(crate) mod freq_prox_terms_writer;
pub(crate) mod freq_prox_terms_writer_per_field;
pub(crate) mod frozen_buffered_updates;
pub mod impact;
pub mod impacts;
pub mod impacts_enum;
pub mod impacts_source;
pub mod index_commit;
pub mod index_deletion_policy;
pub(crate) mod index_file_deleter;
pub mod index_file_names;
pub mod index_options;
pub mod index_reader;
pub mod index_reader_context;
pub mod index_sorter;
pub mod index_writer;
pub mod index_writer_config;
pub mod index_writer_event_listener;
pub mod indexable_field;
pub mod indexable_field_type;
pub(crate) mod indexing_chain;
pub mod keep_only_last_commit_deletion_policy;
pub mod knn_vector_values;
pub mod leaf_metadata;
pub mod leaf_reader;
pub mod leaf_reader_context;
pub mod live_index_writer_config;
pub(crate) mod lockable_concurrent_approximate_priority_queue;
pub mod log_byte_size_merge_policy;
pub mod log_doc_merge_policy;
pub mod log_merge_policy;
pub(crate) mod mapped_multi_fields;
pub(crate) mod mapping_multi_postings_enum;
pub mod merge_policy;
pub mod merge_rate_limiter;
pub mod merge_scheduler;
pub mod merge_state;
pub mod merge_trigger;
pub mod multi_bits;
pub mod multi_doc_values;
pub(crate) mod multi_fields;
pub mod multi_postings_enum;
pub mod multi_reader;
pub mod multi_sorter;
pub mod multi_terms;
mod multi_terms_enum;
pub mod no_deletion_policy;
pub mod no_merge_policy;
pub mod no_merge_scheduler;
pub(crate) mod norm_values_writer;
pub mod numeric_doc_values;
pub mod numeric_doc_values_field_updates;
pub(crate) mod numeric_doc_values_writer;
pub mod one_merge_wrapping_merge_policy;
pub mod ord_term_state;
pub mod ordinal_map;
pub mod parallel_composite_reader;
pub mod parallel_leaf_reader;
pub(crate) mod parallel_postings_array;
pub(crate) mod pending_deletes;
pub(crate) mod pending_soft_deletes;
pub mod persistent_snapshot_deletion_policy;
pub mod point_values;
pub(crate) mod point_values_writer;
pub mod postings_enum;
pub mod prefix_coded_terms;
pub mod query_timeout;
mod query_timeout_impl;
pub(crate) mod reader_pool;
pub mod reader_slice;
pub mod reader_util;
pub(crate) mod readers_and_updates;
pub mod segment_commit_info;
mod segment_core_readers;
mod segment_doc_values;
pub(crate) mod segment_doc_values_producer;
pub mod segment_info;
pub mod segment_infos;
pub(crate) mod segment_merger;
pub mod segment_read_state;
pub mod segment_reader;
pub mod segment_write_state;
pub mod serial_merge_scheduler;
pub mod simple_merged_segment_warmer;
pub mod single_leaf_composite_reader;
pub mod single_terms_enum;
pub mod singleton_sorted_numeric_doc_values;
pub mod singleton_sorted_set_doc_values;
pub mod slow_codec_reader_wrapper;
pub(crate) mod slow_composite_codec_reader_wrapper;
pub mod slow_impacts_enum;
pub mod snapshot_deletion_policy;
pub mod soft_deletes_directory_reader_wrapper;
pub mod soft_deletes_retention_merge_policy;
pub mod sort_field_provider;
pub mod sorted_doc_values;
pub(crate) mod sorted_doc_values_terms_enum;
pub(crate) mod sorted_doc_values_writer;
pub mod sorted_numeric_doc_values;
pub(crate) mod sorted_numeric_doc_values_writer;
pub mod sorted_set_doc_values;
pub(crate) mod sorted_set_doc_values_terms_enum;
pub(crate) mod sorted_set_doc_values_writer;
pub mod sorter;
pub mod sorting_codec_reader;
pub(crate) mod sorting_stored_fields_consumer;
pub(crate) mod sorting_term_vectors_consumer;
pub mod standard_directory_reader;
pub mod stored_field_visitor;
pub mod stored_fields;
pub(crate) mod stored_fields_consumer;
pub mod term;
pub mod term_state;
pub mod term_states;
pub mod term_vectors;
pub(crate) mod term_vectors_consumer;
pub(crate) mod term_vectors_consumer_per_field;
pub mod terms;
pub mod terms_enum;
pub(crate) mod terms_enum_index;
pub mod terms_hash;
pub(crate) mod terms_hash_per_field;
pub mod tiered_merge_policy;
pub mod tracking_tmp_output_directory_wrapper;
pub mod two_phase_commit;
pub mod upgrade_index_merge_policy;
pub mod vector_encoding;
pub mod vector_similarity_function;
pub(crate) mod vector_values_consumer;

pub use doc_id_merger::*;
pub use index_file_names::*;
pub use indexable_field::BinaryValueEnum;

pub mod vector_buffer;
