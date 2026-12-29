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
//! Shared configuration for query parsers.
//!
//! The [standard] module defines settings that parsers with different
//! query languages can share. A parser can separate recognizing syntax,
//! processing individual clauses and building a [query](crate::core::search::query::Query).
//! For example, the Boolean expression `a AND b` groups two terms.
//!
//! ```text
//!   AND
//!  /   \
//! a     b
//! ```
//!
//! After recognizing the terms and operator, a parser can apply its analyzer
//! and validate or rewrite clauses before building the Boolean query.
//! The [classic parser](super::classic) uses this configuration through
//! [`QueryParserBase`](super::classic::query_parser_base::QueryParserBase).

pub mod standard;
