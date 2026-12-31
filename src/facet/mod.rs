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
//! Faceted search groups matching documents by category and reports counts or aggregates.
//!
//! Taxonomy-based faceting assigns global integer ordinals to paths in a separate taxonomy index.
//! Use [`FacetField`] for labels and association fields to attach values for aggregation.
//! Sorted-set doc values represent labels directly in the document index, without a separate
//! taxonomy. Numeric range facets in Lucene can instead group values into ranges chosen at search
//! time.
//!
//! Collect matching documents and any scores needed by the aggregation, then use [`Facets`] to
//! request child labels, specific values or results across dimensions. This module defines the
//! field representations, configuration and result interfaces.

pub mod facet_field;
pub mod facet_result;
pub mod facets;
pub mod facets_config;
pub mod label_and_value;
pub mod multi_facets;
pub mod sortedset;
pub mod taxonomy;
pub mod top_ord_and_float_queue;
pub mod top_ord_and_int_queue;
pub mod top_ord_and_number_queue;

pub use facet_field::FacetField;
pub use facet_result::FacetResult;
pub use facets::Facets;
pub use facets_config::{DimConfig, DrillDownTermsIndexing, FacetsConfig};
pub use label_and_value::LabelAndValue;
pub use multi_facets::MultiFacets;
pub use top_ord_and_float_queue::{OrdAndFloat, TopOrdAndFloatQueue};
pub use top_ord_and_int_queue::{OrdAndInt, TopOrdAndIntQueue};
pub use top_ord_and_number_queue::{OrdAndValue, TopOrdAndNumberQueue};
