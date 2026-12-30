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
//! Searching indexes.
//!
//! # Search basics
//!
//! Most query implementations live here or in the [queries module](mod@crate::queries).
//! Combine queries to express complex conditions and retrieve information about
//! where matches occur in the collection. Applications typically pass a query
//! and the requested hit count to [`IndexSearcher::search`](index_searcher::IndexSearcher::search).
//! After setup the searcher delegates to a weight and its scorers or bulk scorers.
//!
//! # Queries
//!
//! ## Terms
//!
//! [`TermQuery`](term_query::TermQuery) is a simple, commonly used query. It
//! matches and scores every document containing a particular term in a given
//! field. This example looks for the word `term` in `fieldName`.
//!
//! ```rust
//! use rlucene::core::{index::term::Term, search::term_query::TermQuery};
//! let query = TermQuery::new(Term::from_text("fieldName", "term"));
//! # let _ = query;
//! ```
//!
//! ## Boolean combinations
//!
//! A [`BooleanQuery`](boolean_query::BooleanQuery) combines subqueries in
//! [`BooleanClause`](boolean_clause::BooleanClause) values. Each clause has
//! an [`Occur`](boolean_clause::Occur) operator.
//!
//! | Operator | Requirement | Contributes to the score |
//! | --- | --- | --- |
//! | `Should` | Without a `Must` or `Filter`, at least one must match. A higher minimum can be required. | Yes |
//! | `Must` | Every result must satisfy the clause. | Yes |
//! | `Filter` | Every result must satisfy the clause. | No |
//! | `MustNot` | No result may satisfy the clause. | No |
//!
//! Combining too many clauses can produce a `TooManyClauses` error. A typical
//! cause is selecting a Boolean rewrite for a wildcard query with many term
//! clauses. The default limit is 1024. Change it with
//! [`index_searcher::set_max_clause_count`].
//!
//! ## Phrases
//!
//! * [`PhraseQuery`](phrase_query::PhraseQuery) matches a sequence of terms.
//!   Slop determines how far positions may move to match. The default of zero
//!   requires an exact phrase.
//! * `MultiPhraseQuery` accepts alternatives at a position, for example synonyms.
//! * [Interval queries](crate::queries::intervals) also express phrase and
//!   proximity constraints.
//!
//! ## Numeric ranges
//!
//! [`PointRangeQuery`](point_range_query::PointRangeQuery) matches documents in
//! a numeric range. Index the numbers with point fields such as `IntPoint`,
//! `LongPoint`, `FloatPoint` or `DoublePoint`.
//!
//! ## Prefixes, wildcards and regular expressions
//!
//! [`PrefixQuery`](prefix_query::PrefixQuery) finds terms that begin with a given
//! string. It has a specialized implementation for this particular wildcard
//! pattern. [`WildcardQuery`](wildcard_query::WildcardQuery) supports `*` for
//! zero or more characters and `?` for one character. Wildcard queries can be
//! slow, especially with a leading `*` or `?`. Some parsers reject these by
//! default and expose a `set_allow_leading_wildcard` setting to opt in.
//! [`RegexpQuery`](regexp_query::RegexpQuery) accepts more general regular
//! expression patterns.
//!
//! ## Fuzzy matches
//!
//! [`FuzzyQuery`](fuzzy_query::FuzzyQuery) matches terms similar to the supplied
//! term using [Levenshtein distance](https://en.wikipedia.org/wiki/Levenshtein_distance)
//! or its transposition-aware variant. This can account for spelling differences.
//!
//! # How scoring works
//!
//! Why might a document containing five query terms rank below a document
//! containing just one? The Boolean logic of a query determines which documents
//! match. A retrieval model assigns scores to those matches. For a specific
//! document, inspect [`IndexSearcher::explain`](index_searcher::IndexSearcher::explain)
//! and review how the fields were [indexed](crate::core::index). Lucene users
//! also discuss scoring questions on `java-user@lucene.apache.org`.
//!
//! Lucene's [similarity API](similarities_impl) supports pluggable
//! [retrieval models](https://en.wikipedia.org/wiki/Information_retrieval#Model_types)
//! with tuning parameters and extension points. The Lucene literature covers the
//! [vector space model](https://en.wikipedia.org/wiki/Vector_space_model),
//! [probabilistic models](https://en.wikipedia.org/wiki/Probabilistic_relevance_model)
//! such as [Okapi BM25](https://en.wikipedia.org/wiki/Okapi_BM25) and
//! [DFR](https://en.wikipedia.org/wiki/Divergence-from-randomness_model), and
//! [language models](https://en.wikipedia.org/wiki/Language_model). See also the
//! [Lucene information retrieval references](https://wiki.apache.org/lucene-java/InformationRetrieval).
//!
//! ## Fields, documents and boosts
//!
//! A document is a collection of fields. A field type determines properties
//! such as tokenization and storage. Lucene scores fields and combines their
//! contributions to score documents. Length normalization can therefore give
//! different scores to identical content split across two fields or indexed
//! in a single field. Wrap part of a query in a [`BoostQuery`](boost_query::BoostQuery)
//! to change its contribution.
//!
//! ## Changing the scoring formula
//!
//! Use the same similarity when indexing and searching so norms are encoded
//! and decoded consistently. Lucene does not check this for you. Choose a
//! built-in model, adjust its parameters, substitute a component such as the
//! term frequency normalizer in a modular model, or implement a new model.
//! See [ranking models and configuration](similarities_impl) for the writer and
//! searcher entry points.
//!
//! ## Incorporating field values
//!
//! A document can have features that measure its quality independently of the
//! query. Index them with [`FeatureField`](crate::core::document::feature_field::FeatureField)
//! and combine their scores linearly with the similarity score. The following
//! query preserves the original matches and computes
//! `similarity_score + 0.7 * feature_score`.
//!
//! ```rust
//! use rlucene::core::document::feature_field::FeatureField;
//! use rlucene::core::index::term::Term;
//! use rlucene::core::search::{
//!     boolean_clause::Occur, boolean_query::Builder, boost_query::BoostQuery, term_query::TermQuery,
//! };
//! # fn main() -> rlucene::core::util::error::lucene_error::Result<()> {
//! let mut original = Builder::new();
//! original.add(TermQuery::new(Term::from_text("body", "apache")), Occur::Should)?;
//! original.add(TermQuery::new(Term::from_text("body", "lucene")), Occur::Should)?;
//! let feature = FeatureField::new_saturation_query("features", "pagerank")?;
//! let mut combined = Builder::new();
//! combined.add(original.build(), Occur::Must)?;
//! combined.add(BoostQuery::new(feature, 0.7)?, Occur::Should)?;
//! let query = combined.build();
//! # let _ = query;
//! # Ok(())
//! # }
//! ```
//!
//! For more flexibility at a higher execution cost, store features in doc
//! values and combine them using
//! [`FunctionScoreQuery`](crate::queries::function::function_score_query::FunctionScoreQuery).
//! For example, index `popularity` in a `NumericDocValuesField` and compute
//! `similarity_score * ln(popularity)`. One way to implement this formula
//! is to store the natural logarithm of each popularity value of at least one as
//! the bits of an `f64` in the field. Read it with
//! [`double_values_source::from_double_field`] and pass the resulting source to
//! [`FunctionScoreQuery::boost_by_value`](crate::queries::function::function_score_query::FunctionScoreQuery::boost_by_value).
//! Convert the field source with `.into()`. Missing values leave the original score
//! unchanged. A negative or NaN product scores zero. The original query still
//! determines which documents match.
//!
//! # Custom queries
//!
//! A custom query is an advanced extension. It is useful for new retrieval
//! research or when existing queries cannot provide the required match details,
//! as with the original development of span queries. To participate in the built-in
//! query dispatch, a new query must also be represented in the relevant Rust enums.
//!
//! ## Query
//!
//! The [`Query`](query::Query) represents the information requested by the user.
//! The query coordinates creation of weights and scorers.
//! Two important operations are defined by [`QueryBase`](query::QueryBase).
//!
//! * `create_weight` takes a searcher, score mode and boost and creates the
//!   internal representation for this index.
//! * `rewrite` reduces the query to primitive queries, including term and
//!   Boolean queries and other queries that implement weight creation.
//!
//! ## Weight
//!
//! A [`Weight`](weight::Weight) specializes a reusable query for the searcher.
//! Keep searcher-dependent state such as index statistics in the weight so that
//! the query remains reusable.
//!
//! * `scorer` returns a scorer for a segment or `None` when no matches are possible.
//! * `explain` describes how a particular document in a leaf was scored. For
//!   example, a term weight can delegate to `SimScorer::explain` with an
//!   explanation of the frequency and the document norm.
//! * `matches` can supply positions and offsets for highlighting. A match may
//!   also have no term details, as with point queries.
//!
//! ## Scorer
//!
//! A [`Scorer`](scorer::Scorer) iterates matches for one segment and scores
//! the current document. Its document iterator advances through matching IDs,
//! `doc_id` identifies the current document, and `score` calculates its score.
//! A term scorer delegates to the configured similarity's `SimScorer::score`
//! with frequency and norm. Scorers that expose children allow more detailed
//! inspection of the scoring hierarchy.
//!
//! ## Bulk scorer
//!
//! A [`BulkScorer`](bulk_scorer::BulkScorer) scores a range of documents.
//! Its scoring operation accepts a leaf collector, accepted-document bits
//! and a range with an exclusive upper bound. The default implementation
//! iterates a scorer's hits. Some queries, such as Boolean queries, can score
//! a range more efficiently.
//!
//! # Search algorithm
//!
//! 1. The application passes a query and requested hit count to the searcher.
//!    The searcher rewrites the query and creates a reusable weight using the
//!    score mode and boost. A field sort can avoid computing scores when neither
//!    the sort nor the caller needs them.
//! 2. For score order, the searcher uses a `TopScoreDocCollector` to retain
//!    the best hits in a priority queue. A field sort uses a `TopFieldCollector`.
//!    The searcher passes the weight and collector through the lower-level
//!    search API. Score sorting returns `TopDocs` and field sorting returns `TopFieldDocs`.
//! 3. The weight supplies the scorer appropriate to each query and segment.
//!    For a typical multi-term Boolean query, `BooleanWeight` combines scorers
//!    for required, optional and prohibited clauses. The scorer supplier selects
//!    an iterator or bulk scoring strategy for the leaf.
//! 4. In the iterator path, each `next_doc` advances to the next match. A
//!    simple scoring OR can use `DisjunctionScorer` for traversal and
//!    `DisjunctionSumScorer` to sum the matching contributions.

pub(crate) mod abstract_knn_collector;
pub mod approximation_disi;
pub mod boost_attribute;
pub mod bulk_scorer;
pub mod collection_statistics;
pub mod collector;
pub mod collector_manager;
pub mod comparators;
pub mod constant_score_scorer;
pub mod constant_score_weight;
pub(crate) mod disjunction_matches_iterator;
pub mod doc_id_set;
pub mod doc_id_set_iterator;
pub mod doc_id_stream;
pub mod dummy;
pub mod explanation;
pub mod field_comparator;
pub mod field_comparator_source;
pub mod field_doc;
pub mod field_value_hit_queue;
mod filter_leaf_collector;
pub(crate) mod hit_queue;
pub(crate) mod impacts_disi;
pub mod index_searcher;
pub mod knn_collector;
pub mod leaf_collector;
pub mod leaf_field_comparator;
pub mod long_values;
pub mod long_values_source;
pub mod lru_query_cache;
pub mod match_all_docs_query;
pub mod match_no_docs_query;
pub mod matches;
pub mod matches_iterator;
pub mod matches_utils;
pub(crate) mod max_score_accumulator;
pub(crate) mod max_score_cache;
pub mod multi_leaf_field_comparator;
pub mod named_matches;
pub mod positive_scores_only_collector;
pub mod pruning;
pub mod query;
pub mod query_bulk_scorer;
pub(crate) mod query_cache;
pub mod query_caching_policy;
pub mod query_scorer;
pub mod query_visitor;
pub mod scorable;
pub mod score;
pub mod score_caching_wrapping_scorer;
pub mod score_doc;
pub mod score_mode;
pub mod scorer;
pub mod scorer_supplier;
pub mod scorer_types;
pub mod segment_cacheable;
pub mod similarities_impl;
pub mod simple_collector;
pub mod sort_field;
pub mod sort_field_enum;
pub mod sorted_numeric_selector;
pub mod sorted_numeric_sort_field;
pub mod sorted_set_selector;
pub mod sorted_set_sort_field;
pub mod task_executor;
mod term_matches_iterator;
pub mod term_query;
pub(crate) mod term_scorer;
pub mod term_statistics;
pub(crate) mod time_limiting_bulk_scorer;
pub mod top_docs;
pub mod top_docs_collector;

pub use query_cache::{QueryCache, QueryCacheEnum};
pub mod abstract_knn_vector_query;
pub(crate) mod abstract_multi_term_query_constant_score_wrapper;
pub mod abstract_vector_similarity_query;
pub mod automaton_query;
pub mod blended_term_query;
pub(crate) mod block_max_conjunction_bulk_scorer;
pub(crate) mod block_max_conjunction_scorer;
pub mod boolean_clause;
pub mod boolean_query;
pub(crate) mod boolean_scorer;
pub(crate) mod boolean_scorer_supplier;
pub(crate) mod boolean_weight;
pub mod boost_attribute_impl;
pub mod boost_query;
pub mod byte_vector_similarity_query;
pub(crate) mod byte_vector_similarity_values_source;
pub(crate) mod conjunction_bulk_scorer;
pub(crate) mod conjunction_disi;
pub(crate) mod conjunction_scorer;
pub mod conjunction_utils;
pub mod constant_score_query;
pub mod disi_priority_queue;
pub mod disi_wrapper;
pub mod disjunction_disi_approximation;
pub mod disjunction_max_bulk_scorer;
pub mod disjunction_max_query;
pub(crate) mod disjunction_max_scorer;
pub(crate) mod disjunction_score_block_boundary_propagator;
pub(crate) mod disjunction_scorer;
pub(crate) mod disjunction_sum_scorer;
pub mod doc_values_range_iterator;
pub mod doc_values_rewrite_method;
pub mod double_values;
pub mod double_values_source;
pub(crate) mod exact_phrase_matcher;
pub mod field_exists_query;
pub mod filter_doc_id_set_iterator;
pub mod filter_scorable;
pub mod filter_scorer;
pub mod filtered_doc_id_set_iterator;
pub mod float_vector_similarity_query;
pub(crate) mod float_vector_similarity_values_source;
pub(crate) mod fuzzy_automaton_builder;
pub mod fuzzy_query;
pub(crate) mod fuzzy_terms_enum;
pub mod index_or_doc_values_query;
pub mod index_sort_sorted_numeric_doc_values_range_query;
pub mod knn;
pub mod knn_byte_vector_query;
pub mod knn_float_vector_query;
pub mod max_non_competitive_boost_attribute;
pub mod max_non_competitive_boost_attribute_impl;
pub(crate) mod max_score_bulk_scorer;
pub mod multi_collector;
pub mod multi_collector_manager;
pub mod multi_phrase_query;
pub mod multi_term_query;
pub(crate) mod multi_term_query_constant_score_blended_wrapper;
pub(crate) mod multi_term_query_constant_score_wrapper;
pub mod n_gram_phrase_query;
pub mod phrase_matcher;
pub(crate) mod phrase_positions;
pub mod phrase_query;
pub(crate) mod phrase_queue;
pub(crate) mod phrase_scorer;
pub(crate) mod phrase_weight;
pub mod point_in_set_query;
pub mod point_range_query;
pub mod prefix_query;
pub mod reference_manager;
pub mod regexp_query;
pub(crate) mod req_excl_bulk_scorer;
pub(crate) mod req_excl_scorer;
pub(crate) mod req_opt_sum_scorer;
pub mod rescorer;
pub(crate) mod scorer_util;
pub(crate) mod scoring_rewrite;
pub mod searcher_factory;
pub mod searcher_lifetime_manager;
pub mod searcher_manager;
pub(crate) mod simple_scorable;
pub(crate) mod sloppy_phrase_matcher;
pub mod sort;
pub mod sort_rescorer;
pub mod synonym_query;
pub(crate) mod term_collecting_rewrite;
pub mod term_in_set_query;
pub mod term_range_query;
pub mod time_limiting_knn_collector_manager;
pub mod top_field_collector;
pub mod top_field_collector_manager;
pub mod top_field_docs;
pub mod top_knn_collector;
pub(crate) mod top_score_doc_collector;
pub mod top_score_doc_collector_manager;
pub(crate) mod top_terms_rewrite;
pub mod total_hit_count_collector;
pub mod total_hit_count_collector_manager;
pub mod total_hits;
pub mod two_phase_iterator;
pub mod usage_tracking_query_caching_policy;
pub(crate) mod vector_scorer;
pub(crate) mod vector_similarity_collector;
pub(crate) mod vector_similarity_values_source;
pub(crate) mod wand_scorer;
pub mod weight;
pub mod wildcard_query;

pub mod query_scorer_supplier;
pub mod query_weight;

pub mod query_matches;
