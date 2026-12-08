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
mod date_range;
pub mod multi_field_query_parser;
mod parse_exception;
pub mod query_parser;
pub mod query_parser_base;
pub mod query_parser_constants;
pub mod query_parser_token_manager;
pub mod token;
pub mod token_mgr_error;

/// A parse error reported by the classic query parser.
pub use crate::core::util::error::parse::Parse as ParseException;
