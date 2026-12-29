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

//! Queries that find and use payloads.
//!
//! [`PayloadScoreQuery`](payload_score_query::PayloadScoreQuery) uses the payloads
//! at the positions of all terms matched by a span query to boost the score.

pub mod average_payload_function;
pub mod max_payload_function;
pub mod min_payload_function;
pub mod payload_decoder;
pub mod payload_function;
mod payload_matcher;
mod payload_matcher_factory;
pub mod payload_score_query;
pub mod span_payload_check_query;
pub mod sum_payload_function;
