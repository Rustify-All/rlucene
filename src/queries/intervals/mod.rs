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
//! Experimental queries that search for intervals within fields.
//!
//! # IntervalsSource
//!
//! An [`IntervalsSource`] describes proximity relationships between terms and
//! intervals. Use the factory methods on [`Intervals`] to build sources.
//! Use [`IntervalsSource::intervals`] to iterate over minimal intervals in a
//! leaf, or [`IntervalsSource::matches`] to inspect one document's matches,
//! including offsets and sub-matches when available.
//!
//! ## Basic intervals
//!
//! - [`Intervals::term`] matches a single term.
//! - [`Intervals::phrase_terms`] matches a phrase.
//! - [`Intervals::analyzed_text`] matches a phrase or an unordered sequence
//!   of tokens produced by analyzing text.
//! - [`Intervals::ordered`] matches terms or intervals in the given order.
//! - [`Intervals::unordered`] matches terms or intervals in any order.
//! - [`Intervals::or`] matches a disjunction of terms or intervals.
//! - [`Intervals::wildcard`] matches terms using a wildcard pattern. A trailing
//!   `*` matches any term that starts with the preceding prefix.
//!
//! ## Filters
//!
//! - [`Intervals::maxwidth`] excludes intervals wider than a given limit.
//! - [`Intervals::maxgaps`] excludes intervals with more than the permitted
//!   number of gaps between their immediate sub-intervals.
//! - [`Intervals::contained_by`] keeps intervals contained by another interval.
//! - [`Intervals::not_contained_by`] excludes intervals contained by another interval.
//! - [`Intervals::containing`] keeps intervals that contain another interval.
//! - [`Intervals::not_containing`] excludes intervals that contain another interval.
//! - [`Intervals::non_overlapping`] excludes intervals that overlap another interval.
//! - [`Intervals::not_within`] excludes intervals within a given number of
//!   positions of another interval.
//!
//! See [`Intervals`] for more advanced filters.
//!
//! # IntervalQuery
//!
//! An [`IntervalQuery`] takes a field name and an [`IntervalsSource`]. It matches
//! every document whose field contains an interval defined by the source.
//!
//! # Interval queries in query parsers
//!
//! A parser for interval function expressions can use [`Intervals`] to build
//! a source for each expression and pass it to [`IntervalQuery::new`].

use crate::core::analysis::analyzer::Analyzer;
use crate::core::analysis::caching_token_filter::CachingTokenFilter;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::index::index_reader::Identity;
use crate::core::index::index_reader_context::{IRCLeafReader, IndexReaderContext};
use crate::core::index::leaf_reader::{LRPosting, LeafReader};
use crate::core::index::leaf_reader_context::LeafReaderContext;
use crate::core::index::postings_enum::PostingsEnum;
use crate::core::index::term::Term;
use crate::core::index::terms::TermsPosting;
use crate::core::index::{BytesRef, BytesRefValue};
use crate::core::search::approximation_disi::{ApproximationBitSetAccess, ApproximationDISI};
use crate::core::search::boolean_clause::Occur;
use crate::core::search::doc_id_set_iterator::{
  BitSetIteratorAccess, DocIdSetIterator, DocIdSetIteratorExtensions, NO_MORE_DOCS,
};
use crate::core::search::dummy::dummy_scorable::DummyScorable;
use crate::core::search::explanation::Explanation;
use crate::core::search::fuzzy_query::FuzzyQuery;
use crate::core::search::index_searcher::{IndexSearcher, get_max_clause_count};
use crate::core::search::matches_iterator::MatchesIterator;
use crate::core::search::matches_utils::for_field;
use crate::core::search::query::{
  Query, QueryBase, QueryRef, QueryWeightMatches, QueryWeightMatchesIterator,
};
use crate::core::search::query_visitor::QueryVisitor;
use crate::core::search::scorable::{FixedScore, Scorable};
use crate::core::search::score_mode::ScoreMode;
use crate::core::search::scorer::{Scorer, TwoPhaseState};
use crate::core::search::segment_cacheable::SegmentCacheable;
use crate::core::search::similarities_impl::similarities::Similarity;
use crate::core::search::two_phase_iterator::{TwoPhaseIterator, as_doc_id_set_iterator};
use crate::core::search::weight::{DefaultScorerSupplier, Weight};
use crate::core::search::wildcard_query::to_automaton;
use crate::core::util::accountable::Accountable;
use crate::core::util::attribute_source::{AttributeKey, AttributeSource, Attributes};
use crate::core::util::automation::compiled_automaton::CompiledAutomaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::bytes_ref_iterator::BytesRefIterator;
use crate::core::util::close::Closeable;
use crate::core::util::core_helper::HasIdentity;
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::graph::graph_token_stream_finite_strings::GraphTokenStreamFiniteStrings;
use crate::core::util::ram_usage_estimator::QUERY_DEFAULT_RAM_BYTES_USED;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

// Each iterator type identifies one variant. The conversion moves the cursor
// into the enum when a caller needs to store different iterator types together.
macro_rules! define_iterator_enum {
  (
    $(#[$meta:meta])*
    pub enum $name:ident<$p:ident> {
      $($(#[$attr:meta])* $variant:ident($iterator:ty),)+
    }
  ) => {
    $(#[$meta])*
    pub enum $name<$p> {
      $($(#[$attr])* $variant($iterator),)+
    }

    $(
      $(#[$attr])*
      impl<$p> From<$iterator> for $name<$p> {
        fn from(iterator: $iterator) -> Self {
          Self::$variant(iterator)
        }
      }
    )+
  };
}

mod block_intervals_source;
mod caching_matches_iterator;
mod conjunction_interval_iterator;
mod conjunction_intervals_source;
mod conjunction_matches_iterator;
mod contained_by_intervals_source;
mod containing_intervals_source;
mod difference_intervals_source;
mod disi_priority_queue;
mod disjunction_disi_approximation;
mod disjunction_intervals_source;
mod disjunctions;
mod extended_interval_iterator;
mod extended_intervals_source;
#[path = "intervals.rs"]
mod factories;
mod filtered_intervals_source;
mod filtering_interval_iterator;
mod fixed_field_intervals_source;
mod interval_builder;
mod interval_filter;
mod interval_iterator;
mod interval_iterator_enum;
mod interval_matches;
mod interval_matches_adapters;
mod interval_matches_iterator;
mod interval_query;
mod interval_score_function;
mod interval_scorer;
mod interval_sub_matches_iterator;
mod intervals_source;
mod intervals_source_enum;
mod minimizing_conjunction_intervals_source;
mod minimum_should_match_intervals_source;
mod multi_term_intervals_source;
mod no_match_intervals_source;
mod non_overlapping_intervals_source;
mod not_contained_by_intervals_source;
mod not_containing_intervals_source;
mod offset_intervals_source;
mod ordered_intervals_source;
mod overlapping_intervals_source;
mod payload_filtered_term_intervals_source;
mod relative_iterator;
mod repeating_intervals_source;
mod term_intervals_source;
mod unordered_intervals_source;

use block_intervals_source::{BlockIntervalIterator, BlockIntervalsSource};
use caching_matches_iterator::{CachedIntervalSubMatches, CachingMatchesIterator};
use conjunction_interval_iterator::ConjunctionIntervalIterator;
use conjunction_interval_iterator::impl_conjunction_doc_iterator;
use conjunction_intervals_source::ConjunctionIntervalsSource;
use conjunction_matches_iterator::{ConjunctionMatchesIterator, SingletonMatchesIterator};
use contained_by_intervals_source::{ContainedByIntervalIterator, ContainedByIntervalsSource};
use containing_intervals_source::{ContainingIntervalIterator, ContainingIntervalsSource};
use disjunction_intervals_source::DisjunctionIntervalIterator;
use disjunction_intervals_source::DisjunctionIntervalMatchesIterator;
use disjunctions::Disjunctions;
use extended_interval_iterator::ExtendedIntervalIterator;
pub use extended_intervals_source::ExtendedIntervalsSource;
use extended_intervals_source::WithoutOffsetsMatchesIterator;
pub use factories::Intervals;
pub use filtered_intervals_source::MaxWidth;
use filtered_intervals_source::{
  FilteredIntervalsSource, MaxGaps, MaxGapsIntervalIterator, MaxWidthIntervalIterator,
};
use filtering_interval_iterator::{FilteringIntervalIterator, filtering_interval_methods};
pub use fixed_field_intervals_source::FixedFieldIntervalsSource;
pub use interval_builder::IntervalBuilder;
use interval_filter::{IntervalFilter, impl_interval_filter};
use interval_iterator::IntervalPosition;
pub use interval_iterator::{IntervalIterator, NO_MORE_INTERVALS};
pub use interval_iterator_enum::IntervalIteratorEnum;
pub use interval_matches::IntervalMatchesIteratorEnum;
use interval_matches_adapters::{AsMatchesIterator, IntervalMatches, WrappedMatchesIterator};
pub use interval_matches_iterator::IntervalMatchesIterator;
pub use interval_query::{IntervalQuery, IntervalWeight, IntervalWeightMatchesIterator};
use interval_score_function::{IntervalScoreFunction, IntervalScoreFunctionEnum};
pub use interval_scorer::IntervalScorer;
pub use interval_sub_matches_iterator::IntervalSubMatchesIterator;
pub use intervals_source::IntervalsSource;
pub use intervals_source_enum::IntervalsSourceEnum;
use minimizing_conjunction_intervals_source::MatchCallback;
use minimizing_conjunction_intervals_source::MinimizingConjunctionIntervalsSource;
use minimum_should_match_intervals_source::MinimumMatchesIterator;
use minimum_should_match_intervals_source::{
  MinimumShouldMatchIntervalIterator, MinimumShouldMatchIntervalsSource,
};
pub use multi_term_intervals_source::MultiTermIntervalsSource;
use multi_term_intervals_source::MultiTermMatchesIterator;
pub use no_match_intervals_source::NoMatchIntervalsSource;
pub use non_overlapping_intervals_source::NonOverlappingIntervalsSource;
use non_overlapping_intervals_source::NonOverlappingIterator;
use not_contained_by_intervals_source::{NotContainedByIntervalsSource, NotContainedByIterator};
use not_containing_intervals_source::{NotContainingIntervalsSource, NotContainingIterator};
use offset_intervals_source::{OffsetIntervalIterator, OffsetIntervalsSource};
use ordered_intervals_source::{OrderedIntervalIterator, OrderedIntervalsSource};
use overlapping_intervals_source::OverlappingIntervalIterator;
pub use overlapping_intervals_source::OverlappingIntervalsSource;
pub use payload_filtered_term_intervals_source::PayloadFilteredTermIntervalsSource;
use payload_filtered_term_intervals_source::{
  PayloadFilteredTermIntervalIterator, PayloadFilteredTermIntervalMatchesIterator,
};
use relative_iterator::{RelativeIterator, impl_relative_iterator, relative_interval_methods};
use repeating_intervals_source::DuplicateMatchesIterator;
use repeating_intervals_source::{DuplicateIntervalIterator, RepeatingIntervalsSource};
pub use term_intervals_source::TermIntervalsSource;
use term_intervals_source::{TermIntervalIterator, TermIntervalMatchesIterator};
use unordered_intervals_source::{UnorderedIntervalIterator, UnorderedIntervalsSource};
