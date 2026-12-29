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
//! Highlighting search terms.
//!
//! This module provides “keyword in context” snippets for search results.
//! [`Highlighter`](highlighter::Highlighter) extracts the most interesting parts of a text
//! and highlights the matching terms. It uses a [`Fragmenter`](fragmenter::Fragmenter)
//! to split the text, a [`Scorer`](scorer::Scorer) to score fragments and a
//! [`Formatter`](formatter::Formatter) to mark up the terms.
//!
//! # Example
//!
//! Suppose each indexed document has two stored fields containing the same text.
//! The `tv` field has term vectors with offsets and the `notv` field has no term vectors.
//! Search the latter field and highlight both, using the same analyzer as at index time.
//!
//! ```no_run
//! use rlucene::core::analysis::standard::standard_analyzer::StandardAnalyzer;
//! use rlucene::core::index::{directory_reader, index_reader::IndexReader,
//!     stored_fields::StoredFields, term_vectors::TermVectors};
//! use rlucene::core::search::index_searcher;
//! use rlucene::core::store::mmap_directory::MMapDirectory;
//! use rlucene::core::util::error::lucene_error::Result;
//! use rlucene::highlighter::search::highlight::{
//!     highlighter::Highlighter, highlighter_input::HighlighterInput,
//!     query_scorer::QueryScorer, simple_html_formatter::SimpleHTMLFormatter,
//!     token_sources::TokenSources,
//! };
//! use rlucene::queryparser::classic::{query_parser::QueryParser,
//!     query_parser_base::ClassicQueryParser};
//! use std::sync::Arc;
//!
//! fn snippets(path: &std::path::Path) -> Result<()> {
//!     let directory = Arc::new(MMapDirectory::new(path)?);
//!     let searcher = index_searcher::from_reader(directory_reader::open(directory)?)?;
//!     let parser = QueryParser::new("notv", StandardAnalyzer::new());
//!     let query = parser.parse("million")?;
//!     let analyzer = parser.base().query_builder().get_analyzer();
//!     let hits = searcher.search(query.clone(), 10)?;
//!     let mut highlighter = Highlighter::with_formatter(
//!         SimpleHTMLFormatter::new(), QueryScorer::new(query),
//!     );
//!     let mut stored = searcher.stored_fields()?;
//!     let mut vectors = searcher.get_index_reader().term_vectors()?;
//!     for hit in hits.score_docs {
//!         let doc = stored.document(hit.doc)?;
//!         let fields = vectors.get(hit.doc)?;
//!         for field in ["notv", "tv"] {
//!             let Some(text) = doc.get(field)? else { continue };
//!             // Reanalyze "notv" and use the term vector for "tv".
//!             let stream = TokenSources::get_token_stream(
//!                 field, fields.as_ref(), &text, analyzer, -1,
//!             )?;
//!             let input = HighlighterInput::from_token_source(stream);
//!             // For a single string, use get_best_fragments_with_separator(input, &text, 3, "...").
//!             for frag in highlighter.get_best_text_fragments(input, &text, false, 10)? {
//!                 if frag.get_score() > 0.0 {
//!                     println!("{frag}");
//!                 }
//!             }
//!         }
//!         println!("-------------");
//!     }
//!     Ok(())
//! }
//! ```
//!
//! # Encoding support added on 6 February 2005
//!
//! Thanks to Nicko Cadell, the highlighter accepts an [`Encoder`](encoder::Encoder).
//! [`SimpleHTMLEncoder`](simple_html_encoder::SimpleHTMLEncoder) escapes characters such as
//! `&` for XHTML. Some languages may need a more comprehensive encoder. For an example, see
//! [`escapeHtml` in Apache Commons Lang](http://svn.apache.org/viewcvs.cgi/jakarta/commons/proper/lang/trunk/src/java/org/apache/commons/lang/StringEscapeUtils.java?rev=137958&view=markup).
//!
//! # Features added on 22 December 2004
//!
//! - **Faster highlighting with term vectors.** The highlighter takes a token stream,
//!   typically produced by an analyzer. [`TokenSources`](token_sources::TokenSources)
//!   can also reconstruct streams from term vectors using the position information
//!   then newly available in Lucene's development version.
//! - **Color intensity by score.** [`GradientFormatter`](gradient_formatter::GradientFormatter)
//!   uses a color scale to emphasize the terms that explain a match. Subtle variations
//!   can show why a `MoreLikeThis` query found two documents similar.
//! - **Better summaries with inverse document frequency (IDF).** Supply an index reader to
//!   [`QueryScorer`](query_scorer::QueryScorer) to weight terms by IDF when choosing the
//!   most significant fragments and coloring important words more strongly. For preweighted
//!   terms, [`get_max_term_weight`](query_scorer::QueryScorer::get_max_term_weight)
//!   gives the top score to pass to the gradient formatter for the strongest color.

pub mod default_encoder;
pub mod encoder;
pub mod formatter;
pub mod fragmenter;
pub mod gradient_formatter;
pub mod highlighter;
pub mod highlighter_input;
mod limit_token_offset_filter;
pub mod null_fragmenter;
pub mod offset_limit_token_filter;
pub mod position_span;
pub mod query_scorer;
pub mod query_term_extractor;
pub mod query_term_scorer;
pub mod scorer;
pub mod simple_fragmenter;
pub mod simple_html_encoder;
pub mod simple_html_formatter;
pub mod simple_span_fragmenter;
pub mod span_gradient_formatter;
pub mod term_vector_leaf_reader;
pub mod text_fragment;
pub mod token_group;
pub mod token_sources;
pub mod token_stream_from_term_vector;
pub mod weighted_span_term;
pub mod weighted_span_term_extractor;
pub mod weighted_term;

/// Error returned when tokens in a token stream are incompatible with the supplied
/// text.
pub use crate::core::util::error::InvalidTokenOffsetsError;
