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
//! Support for testing indexes.
//!
//! `RandomIndexWriter` randomizes indexing operations. `MockRandomMergePolicy`
//! makes random merge decisions.

pub mod alcoholic_merge_policy;
pub mod all_deleted_filter_reader;
pub mod asserting_directory_reader;
pub mod asserting_leaf_reader;
pub mod base_compound_format_test_case;
pub mod base_compressing_doc_values_format_test_case;
pub mod base_doc_values_format_test_case;
pub mod base_field_info_format_test_case;
pub mod base_index_file_format_test_case;
pub mod base_knn_vectors_format_test_case;
pub mod base_live_docs_format_test_case;
pub mod base_merge_policy_test_case;
pub mod base_norms_format_test_case;
pub mod base_points_format_test_case;
pub mod base_postings_format_test_case;
pub mod base_segment_info_format_test_case;
pub mod base_stored_fields_format_test_case;
pub mod base_term_vectors_format_test_case;
pub mod base_test_check_index;
pub mod deletion_policy;
pub mod directory_reader_enum;
pub mod doc_helper;
pub mod force_merge_policy;
pub mod legacy_base_doc_values_format_test_case;
pub mod merge_policy;
pub mod merging_codec_reader;
pub mod merging_directory_reader_wrapper;
pub(crate) mod mismatched_codec_reader;
pub mod mismatched_leaf_reader;
pub mod mock_index_writer_event_listener;
pub mod mock_random_merge_policy;
pub(crate) mod mock_random_wrapped_reader;
pub mod own_cache_key_multi_reader;
pub mod per_thread_pk_lookup;
pub mod random_codec;
pub mod random_index_writer;
pub mod random_postings_tester;
pub mod suppressing_concurrent_merge_scheduler;
pub mod term_vectors;
pub mod test_add_indexes;
pub mod test_binary_doc_values_updates;
pub mod test_check_index;
pub mod test_concurrent_merge_scheduler;
pub mod test_flush_by_ram_or_counts_policy;
pub mod test_index_file_deleter;
pub mod test_index_sorting;
pub mod test_index_writer;
pub(crate) mod test_index_writer_force_merge;
pub mod test_index_writer_merge_policy;
pub mod test_index_writer_merging;
pub mod test_index_writer_reader;
pub(crate) mod test_intersect_visitor;
pub(crate) mod test_one_merge_wrapping_merge_policy;
pub mod test_pending_soft_deletes;
pub mod test_segment_reader;
pub(crate) mod test_segment_to_thread_mapping;
pub(crate) mod test_stored_fields_consumer;
pub mod test_terms_hash_per_field;
pub mod test_tragic_index_writer_deadlock;
pub mod threaded_indexing_and_searching_test_case;
