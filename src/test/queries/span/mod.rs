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

pub(crate) mod asserting_span_query;
pub(crate) mod asserting_span_weight;
pub(crate) mod asserting_spans;
mod base_span_explanation_test_case;
mod span_test_util;
mod test_basics;
mod test_field_masking_span_query;
mod test_filter_spans;
mod test_near_spans_ordered;
mod test_span_collection;
mod test_span_contain_query;
mod test_span_explanations;
mod test_span_explanations_of_non_matches;
mod test_span_first_query;
mod test_span_matches;
mod test_span_multi_term_query_wrapper;
mod test_span_near_query;
mod test_span_not_query;
mod test_span_or_query;
mod test_span_query_visitor;
mod test_span_search_equivalence;
mod test_span_term_query;
mod test_spans;
mod test_spans_enum;
