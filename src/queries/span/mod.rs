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
//! The calculus of spans.
//!
//! [`Spans`](spans::Spans) enumerates triples of document ID, start position and
//! end position. The span operators combine these matches in different ways.
//!
//! * [`SpanTermQuery`](span_term_query::SpanTermQuery) matches occurrences of a term.
//!   Avoid it for terms indexed at position `i32::MAX`.
//! * [`SpanNearQuery`](span_near_query::SpanNearQuery) finds spans near one another.
//!   Combine term queries to search for a phrase or other near queries to search
//!   for phrases near one another.
//! * [`SpanWithinQuery`](span_within_query::SpanWithinQuery) matches spans inside
//!   other spans.
//! * [`SpanContainingQuery`](span_containing_query::SpanContainingQuery) matches
//!   spans that contain other spans.
//! * [`SpanOrQuery`](span_or_query::SpanOrQuery) merges spans from several queries.
//! * [`SpanNotQuery`](span_not_query::SpanNotQuery) removes matches of one query
//!   that overlap or come near another. This can implement a within-paragraph search.
//! * [`SpanFirstQuery`](span_first_query::SpanFirstQuery) restricts matches to the
//!   beginning of a document by setting a limit on the exclusive end position.
//! * [`SpanPositionRangeQuery`](span_position_range_query::SpanPositionRangeQuery)
//!   generalizes this restriction to arbitrary portions of the document.
//!
//! A combined span is the smallest span that covers its inputs. For two spans,
//! it starts at the earlier start and ends at the later end.
//!
//! # Combining spans and other queries
//!
//! Find “John Kerry” within ten words of “George Bush” in the first 100 words
//! of the `content` field. Each phrase is ordered with no gaps. The two phrases
//! can appear in either order. Span queries can be mixed freely with other
//! Lucene queries, so a Boolean query can also require the word “iraq”.
//!
//! ```rust
//! use rlucene::core::index::term::Term;
//! use rlucene::core::search::{boolean_clause::Occur, boolean_query::Builder, term_query::TermQuery};
//! use rlucene::queries::span::{
//!     span_first_query::SpanFirstQuery, span_near_query::SpanNearQuery,
//!     span_query::SpanQueryEnum, span_term_query::SpanTermQuery,
//! };
//! # fn main() -> rlucene::core::util::error::lucene_error::Result<()> {
//! let term = |word: &str| SpanQueryEnum::from(SpanTermQuery::new(Term::from_text("content", word)));
//! let john_kerry = SpanNearQuery::new([term("john"), term("kerry")], 0, true)?;
//! let george_bush = SpanNearQuery::new([term("george"), term("bush")], 0, true)?;
//! let near = SpanNearQuery::new([john_kerry.into(), george_bush.into()], 10, false)?;
//! let at_start = SpanFirstQuery::new(near.into(), 100);
//!
//! let mut builder = Builder::new();
//! builder.add(SpanQueryEnum::from(at_start), Occur::Must)?;
//! builder.add(TermQuery::new(Term::from_text("content", "iraq")), Occur::Must)?;
//! let query = builder.build();
//! # let _ = query;
//! # Ok(())
//! # }
//! ```

mod conjunction_spans;
mod contain_spans;
pub mod field_masking_span_query;
pub mod filter_spans;
mod near_spans_ordered;
mod near_spans_unordered;
pub mod span_collector;
mod span_contain_query;
pub mod span_containing_query;
pub(crate) mod span_disi_priority_queue;
pub(crate) mod span_disi_wrapper;
pub(crate) mod span_disjunction_disi_approximation;
pub mod span_first_query;
pub mod span_multi_term_query_wrapper;
pub mod span_near_query;
pub mod span_not_query;
pub mod span_or_query;
pub mod span_position_check_query;
pub(crate) mod span_position_queue;
pub mod span_position_range_query;
pub mod span_query;
pub mod span_scorer;
pub mod span_term_query;
pub mod span_weight;
pub mod span_within_query;
pub mod spans;
pub mod term_spans;
