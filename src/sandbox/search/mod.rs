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
//! [`TermAutomatonQuery`](term_automaton_query::TermAutomatonQuery) is a flexible graph-based
//! proximity query. For geospatial queries, see
//! [`LatLonBoundingBox`](super::document::lat_lon_bounding_box::LatLonBoundingBox).

pub mod large_num_hits_top_docs_collector;
pub mod phrase_wildcard_query;
pub mod term_automaton_query;
pub(crate) mod term_automaton_scorer;
pub mod token_stream_to_term_automaton_query;
