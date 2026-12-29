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
//! The logical representation of documents for indexing and searching, with
//! utilities for working with documents and their fields.
//!
//! # Documents and indexable fields
//!
//! A [`Document`](document::Document) is a collection of
//! [`IndexableField`](crate::core::index::indexable_field::IndexableField) values.
//! Each field represents content to index or store. Its properties determine how
//! Lucene handles the content, including whether to index, tokenize or store it.
//! See [`Field`](field::Field) for details. Documents are commonly described as
//! collections of fields even when the concrete field types differ.
//!
//! # Working with documents
//!
//! The application creates a document from its input, whether a Word document,
//! plain text, a PDF, an Excel spreadsheet or some other format. It decides how
//! to extract the content and map it to fields. Other projects provide tools to
//! help convert files to Lucene documents.
//!
//! [`DateTools`](date_tools::DateTools) makes dates and times searchable.
//! [`IntPoint`](int_point::IntPoint), [`LongPoint`](long_point::LongPoint),
//! [`FloatPoint`](float_point::FloatPoint) and [`DoublePoint`](double_point::DoublePoint)
//! index numbers, including dates represented as numbers, for fast range queries
//! with [`PointRangeQuery`](crate::core::search::point_range_query::PointRangeQuery).

pub(crate) mod base_shape_doc_values_query;
pub mod binary_doc_values_field;
pub mod binary_point;
pub mod binary_range_doc_values;
pub mod binary_range_field_range_query;
pub mod date_tools;
pub mod doc_values_long_hash_set;
#[allow(clippy::module_inception)]
pub mod document;
pub mod document_stored_field_visitor;
pub mod double_doc_values_field;
pub mod double_field;
pub mod double_point;
pub mod double_range;
pub mod double_range_doc_values_field;
pub mod double_range_slow_range_query;
pub mod dummy;
pub mod feature_double_values_source;
pub mod feature_field;
pub mod feature_query;
pub mod feature_sort_field;
pub mod field;
pub mod field_type;
pub mod fields;
pub mod float_doc_values_field;
pub mod float_field;
pub mod float_point;
pub mod float_range;
pub mod float_range_doc_values_field;
pub mod float_range_slow_range_query;
pub mod inet_address_point;
pub mod inet_address_range;
pub mod int_field;
pub mod int_point;
pub mod int_range;
pub mod int_range_doc_values_field;
pub mod int_range_slow_range_query;
pub mod invertable_field;
pub mod keyword_field;
pub mod knn_byte_vector_field;
pub mod knn_float_vector_field;
pub(crate) mod lat_lon_doc_values_box_query;
pub mod lat_lon_doc_values_field;
pub(crate) mod lat_lon_doc_values_query;
pub mod lat_lon_point;
pub(crate) mod lat_lon_point_distance_comparator;
pub(crate) mod lat_lon_point_distance_feature_query;
pub(crate) mod lat_lon_point_distance_query;
pub(crate) mod lat_lon_point_query;
pub(crate) mod lat_lon_point_sort_field;
pub mod lat_lon_shape;
pub(crate) mod lat_lon_shape_bounding_box_query;
pub mod lat_lon_shape_doc_values;
pub mod lat_lon_shape_doc_values_field;
pub(crate) mod lat_lon_shape_doc_values_query;
pub(crate) mod lat_lon_shape_query;
pub mod long_field;
pub mod long_point;
pub mod long_range;
pub mod long_range_doc_values_field;
pub mod long_range_slow_range_query;
mod nearest_neighbor;
pub mod numeric_doc_values_field;
pub mod range_field_query;
pub(crate) mod shape_doc_values;
pub mod shape_doc_values_field;
pub mod shape_field;
pub mod sorted_doc_values_field;
pub mod sorted_numeric_doc_values_field;
pub mod sorted_numeric_doc_values_range_query;
pub(crate) mod sorted_numeric_doc_values_set_query;
pub mod sorted_set_doc_values_field;
pub(crate) mod sorted_set_doc_values_range_query;
pub(crate) mod spatial_query;
pub mod stored_field;
pub mod string_field;
pub mod text_field;
pub mod xy_doc_values_field;
pub(crate) mod xy_doc_values_point_in_geometry_query;
pub(crate) mod xy_point_distance_comparator;
pub mod xy_point_field;
pub(crate) mod xy_point_in_geometry_query;
pub(crate) mod xy_point_sort_field;
pub mod xy_shape;
pub mod xy_shape_doc_values;
pub mod xy_shape_doc_values_field;
pub(crate) mod xy_shape_doc_values_query;
pub(crate) mod xy_shape_query;
