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
//! Block joins between parent and child documents and joins based on shared field values.

pub(crate) mod base_global_ordinal_scorer;
pub mod bit_set_producer;
pub mod block_join_selector;
pub mod check_join_index;
pub mod diversifying_children_byte_knn_vector_query;
pub mod diversifying_children_float_knn_vector_query;
pub mod diversifying_nearest_children_knn_collector;
pub mod diversifying_nearest_children_knn_collector_manager;
mod doc_values_terms_collector;
mod generic_terms_collector;
mod global_ordinals_collector;
pub mod global_ordinals_query;
mod global_ordinals_with_score_collector;
pub mod global_ordinals_with_score_query;
pub mod join_util;
pub mod parent_children_block_join_query;
pub mod point_in_set_including_score_query;
pub mod query_bit_set_producer;
pub mod score_mode;
pub mod seeking_term_set_terms_enum;
mod terms_collector;
pub mod terms_including_score_query;
pub mod terms_query;
mod terms_with_score_collector;
pub mod to_child_block_join_query;
pub mod to_parent_block_join_query;
pub mod to_parent_block_join_sort_field;
pub mod to_parent_doc_values;

pub use bit_set_producer::BitSetProducer;
pub use block_join_selector::{BlockJoinSelector, BlockJoinSelectorType};
pub use check_join_index::CheckJoinIndex;
pub use diversifying_children_byte_knn_vector_query::DiversifyingChildrenByteKnnVectorQuery;
pub use diversifying_children_float_knn_vector_query::DiversifyingChildrenFloatKnnVectorQuery;
pub use diversifying_nearest_children_knn_collector_manager::DiversifyingNearestChildrenKnnCollectorManager;
pub use join_util::JoinUtil;
pub use parent_children_block_join_query::ParentChildrenBlockJoinQuery;
pub use query_bit_set_producer::QueryBitSetProducer;
pub use score_mode::ScoreMode;
pub use seeking_term_set_terms_enum::SeekingTermSetTermsEnum;
pub use to_child_block_join_query::ToChildBlockJoinQuery;
pub use to_parent_block_join_query::ToParentBlockJoinQuery;
pub use to_parent_block_join_sort_field::ToParentBlockJoinSortField;
