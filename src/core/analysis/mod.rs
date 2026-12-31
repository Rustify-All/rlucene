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

//! Text analysis converts input into tokens for indexing and searching.
//!
//! # Parsing, tokenization and analysis
//!
//! Text analysis starts with plain text. An application that accepts HTML,
//! XML, PDF, Word documents or other formats must use an appropriate parser to
//! extract the text first.
//!
//! Tokenization breaks that text into small indexing units. The choice of boundaries
//! affects what a search can find. For example, an application can identify the
//! beginnings and ends of sentences to improve phrase and proximity searches.
//! The standard tokenizer does not identify sentence boundaries.
//!
//! Analysis can also transform the text before tokenization, for example by
//! stripping HTML markup or replacing or removing patterns or fixed strings.
//! After tokenization, common operations include the following.
//!
//! - [Stemming](https://en.wikipedia.org/wiki/Stemming) can reduce “bikes” to
//!   “bike”, so that a search for “bike” finds both forms.
//! - [Stop word filtering](https://en.wikipedia.org/wiki/Stop_words) removes
//!   common words such as “the”, “and” and “a”. This can shrink the index,
//!   improve performance and reduce noise in search results.
//! - [Text normalization](https://en.wikipedia.org/wiki/Text_normalization) can
//!   strip accents and other marks to make words easier to match.
//! - [Synonym expansion](https://en.wikipedia.org/wiki/Synonym) can add
//!   alternatives at the same token position, so that searches for any member
//!   of a synonym set can match.
//!
//! # Choosing an analysis chain
//!
//! Four traits define how strings and readers become indexable tokens.
//!
//! - [`Analyzer`](analyzer::Analyzer) is a factory for analysis chains. It can
//!   use the field name to select components, wrap the input reader and supply
//!   a [`TokenStream`](token_stream::TokenStream) for indexing or searching.
//! - [`CharFilter`](char_filter::CharFilter) transforms a
//!   [`Reader`](reader::Reader) before tokenization. It tracks changes to
//!   character offsets so that highlighting can use the original text. Several
//!   character filters can be chained.
//! - [`Tokenizer`](tokenizer::Tokenizer) is a token stream that accepts the
//!   resulting reader and breaks its text into tokens. A tokenizer operates on
//!   its input independently of the field name.
//! - [`TokenFilter`](token_filter::TokenFilter) is a token stream that processes
//!   tokens from another stream. A filter can remove tokens, stem words, add
//!   synonyms or fold case. A tokenizer can also be used by itself.
//!
//! For a particular combination, implement [`create_components`](analyzer::Analyzer::create_components)
//! and, for reader preprocessing, [`init_reader`](analyzer::Analyzer::init_reader).
//! A local implementation can serve a single use, while a named reusable type
//! can supply the same chain throughout an application. Start by checking
//! [`StandardAnalyzer`](standard::standard_analyzer::StandardAnalyzer). It
//! suffices for many applications. See this module for other implementations.
//!
//! Most analyzers process all fields the same way. To use different chains
//! for different fields, select the components by field name and keep them
//! separate with [per-field reuse](analyzer::AnalyzerStoredValue::per_field).
//! For language-specific processing, check the available components and
//! consider whether an external library supplies the transformation you need.
//! The [analysis-common reference](https://lucene.apache.org/core/10_1_0/analysis/common/)
//! and the [Lucene user mailing list](https://lucene.apache.org/core/discussion.html)
//! are useful resources when designing a custom analyzer.
//!
//! Analysis can dominate indexing time. Extra processing usually makes indexing
//! slower. A whitespace tokenizer followed by a stop filter may suffice.
//! Benchmark the cost of the chain on representative input.
//!
//! # Invoking the analyzer
//!
//! Normally an application supplies the analyzer and the index writer calls it.
//! `IndexWriter::add_document` analyzes the indexed, tokenized fields in the
//! document. A query parser may invoke the analyzer while parsing search text.
//! Some queries, including wildcard queries, skip full analysis and may use
//! [normalization](analyzer::Analyzer::normalize) instead.
//!
//! To inspect a stream directly, use the same analyzer and library version as
//! the application. In this example the default standard analyzer assembles
//! the tokenizer and filters and passes the prepared reader to the tokenizer.
//! Printing each term and its offsets helps diagnose unexpected tokenization.
//!
//! ```no_run
//! use rlucene::core::analysis::analyzer::Analyzer;
//! use rlucene::core::analysis::standard::standard_analyzer::StandardAnalyzer;
//! use rlucene::core::analysis::token_stream::TokenStream;
//! use rlucene::core::util::IOUtils;
//! use rlucene::core::util::attribute_source::AttributeSource;
//! use rlucene::core::util::close::Closeable;
//! use rlucene::core::util::error::lucene_error::Result;
//!
//! fn main() -> Result<()> {
//!     let analyzer = StandardAnalyzer::new();
//!     let mut stream = analyzer.token_stream("myfield", "some text goes here".into())?;
//!     let result = (|| -> Result<()> {
//!         stream.reset()?; // Required before the first advance.
//!         while stream.increment_token()? {
//!             let attrs = stream.get_attribute_source();
//!             println!("{} [{}..{}]", attrs, attrs.start_offset()?, attrs.end_offset()?);
//!         }
//!         stream.end() // Finish processing, including the final offset.
//!     })();
//!     // Release resources even when reading or finishing failed.
//!     IOUtils::use_or_suppress_result(result, stream.close())
//! }
//! ```
//!
//! ## Matching indexing and search behavior
//!
//! The best analyzer depends on the input and the intended searches. Test the
//! choice on representative text and queries. Both search quality and indexing
//! and search speed depend on the result. See Lucene's
//! [AnalysisParalysis](http://wiki.apache.org/lucene-java/AnalysisParalysis)
//! for background on evaluating analyzers.
//!
//! Start with the same analyzer at indexing and search time so that terms match.
//! A search may require additional stop words, synonym or acronym expansion, or
//! automatic spelling correction. In those cases, adapt the search analyzer and
//! test the effects on matching and performance.
//!
//! # Building a custom analyzer
//!
//! Combine existing components with new ones as needed. A chain consists of
//! optional character filters, a tokenizer and optional token filters. The
//! following details matter for both built-in and custom components.
//!
//! ## Boundaries between field values
//!
//! Each analyzed text value of the same field has its own token stream.
//! The analyzer may reuse the same components for successive values.
//! By default there is no extra position gap between values, so phrases
//! and proximity queries can match across their boundaries.
//!
//! ```ignore
//! let mut document = Document::new();
//! document.add(TextField::from_string("f", "first ends", Store::No)?);
//! document.add(TextField::from_string("f", "starts two", Store::No)?);
//! writer.add_document(&mut document)?;
//! ```
//!
//! The exact phrase “ends starts” can match this document. To put ten extra
//! positions between sections, provide this method in the analyzer's implementation.
//!
//! ```ignore
//! fn get_position_increment_gap(&self, _field_name: &str) -> i32 {
//!     10
//! }
//! ```
//!
//! ## End of input
//!
//! At the end of each field, [`TokenStream::end`](token_stream::TokenStream::end)
//! must leave accurate attributes. The tokenizer sets both offsets to the total
//! input length, including any trailing separators, using the original input's
//! offsets. These count UTF-16 units. Position length and other
//! attributes must also reflect the final state. Default end processing sets the
//! position increment to zero. Components must run that processing before
//! applying their own adjustments, such as trailing skipped positions.
//!
//! ## Position increments
//!
//! With the usual increment of one, each token follows its predecessor at the
//! next position. Phrase and proximity searches use these positions. If an
//! analyzer removes “is” and “the” from “blue is the sky”, the index contains
//! “blue” and “sky” three positions apart. A phrase query for “blue is the sky”
//! using the same analyzer preserves that gap and matches. The phrase “blue sky”
//! places its terms one position apart and misses. If that behavior is undesirable,
//! use a query parser configuration that ignores increments when building phrases.
//!
//! A filter removing tokens must carry their increments forward to keep the token
//! graph valid. Store skipped increments on the filter so `end` can apply
//! any trailing gap. This sketch assumes the input already supplies term
//! and position attributes.
//!
//! ```ignore
//! self.skipped_positions = 0;
//! while input.increment_token()? {
//!     let attrs = input.get_attribute_source_mut();
//!     if stop_words.contains_key(attrs.buffer()?, 0, attrs.length()?) {
//!         self.skipped_positions += attrs.get_position_increment()?;
//!         continue;
//!     }
//!     if self.skipped_positions > 0 {
//!         attrs.add_position_increment(self.skipped_positions)?;
//!     }
//!     return Ok(true);
//! }
//! Ok(false)
//! ```
//!
//! A tokenizer that recognizes sentence boundaries can add one to the first
//! token's increment in each new sentence to inhibit phrase and proximity matches
//! across the boundary. To inject synonyms, emit all alternatives at the original
//! position. Either the original or a synonym can come first, with increment
//! zero for every subsequent alternative. Phrase and proximity searches then
//! see them at the same position. Expand multi-token synonyms as a graph
//! at search time so the query can follow alternative paths.
//!
//! ## Position lengths
//!
//! A token normally occupies a single position. Its position length is useful
//! to graph consumers such as suggesters. Indexing does not store this attribute,
//! so indexed positional queries cannot use it directly.
//!
//! Single-word synonyms can share a position through increments alone.
//!
//! | Term | red | magenta |
//! | --- | ---: | ---: |
//! | Position increment | 1 | 0 |
//!
//! The position of “magenta” equals that of “red”, so consumers see them as
//! alternatives. For a multi-word synonym, increments alone are ambiguous.
//!
//! | Term | IBM | International | Business | Machines |
//! | --- | ---: | ---: | ---: | ---: |
//! | Position increment | 1 | 0 | 1 | 1 |
//!
//! This puts “IBM” alongside “International”. Setting the last two increments
//! to zero would incorrectly make “Business” and “Machines” alternatives for
//! “International” as well. Set the length of “IBM” to three so both paths
//! start and finish at the same positions.
//!
//! | Term | IBM | International | Business | Machines |
//! | --- | ---: | ---: | ---: | ---: |
//! | Position increment | 1 | 0 | 1 | 1 |
//! | Position length | 3 | 1 | 1 | 1 |
//!
//! ## Keeping streams valid
//!
//! - The first position increment must be positive. Positions must never go backwards.
//! - Tokens that start at the same position must have the same start offset.
//!   Tokens ending at the same position, including their position lengths,
//!   must have the same end offset.
//! - A tokenizer must clear attributes on each advance and finish with both
//!   offsets set to the final input offset.
//! - Filters should preserve offsets and position lengths. If the operation
//!   requires changing offsets, consider implementing it in a tokenizer.
//! - Avoid inserting positions in filters. Clear attributes before adding a token
//!   and give additional tokens at the same position an increment of zero.
//! - When removing tokens, add their increments to the next token's increment.
//!
//! Check these invariants especially carefully when chaining synonym or n-gram
//! filters that manipulate offsets or positions.
//!
//! # Token streams and attributes
//!
//! The indexing API allows an indexer to store custom data
//! structures on disk. Analysis carries information from the document to
//! the indexer and between components of an analysis chain.
//!
//! An [`Attribute`](crate::core::util::attribute::Attribute) carries one kind
//! of information about a token. An [`AttributeSource`](crate::core::util::attribute_source::AttributeSource)
//! provides access to that information. A stream's
//! [`Attributes`](crate::core::util::attribute_source::Attributes) register
//! one implementation per attribute key. A single type can implement several
//! attribute traits. A filter and its input normally share this storage.
//!
//! | Common attribute | Meaning |
//! | --- | --- |
//! | `CharTermAttribute` | The term's character sequence. Access its length and individual characters, append text, or use the text for pattern matching. |
//! | `OffsetAttribute` | The source range, with an inclusive start and exclusive end, in UTF-16 code units for Lucene text tokenizers. |
//! | `PositionIncrementAttribute` | The distance from the previous token's starting position. |
//! | `PositionLengthAttribute` | The number of positions occupied by this token. |
//! | `PayloadAttribute` | Optional bytes associated with this occurrence. |
//! | `TypeAttribute` | The lexical type, normally `"word"`. |
//! | `FlagsAttribute` | Optional flags that convey information to other filters. |
//! | `KeywordAttribute` | Keyword-aware filters can leave the token unchanged when `is_keyword` returns `true`. |
//!
//! ## Stream lifetime
//!
//! Call `close` on the stream to release the input, then drop the guard
//! to release the exclusive borrow. Dropping a guard alone does not run
//! the stream's `close` method. The analyzer's
//! [reuse strategy](analyzer::ReuseStrategy) normally retains the tokenizer and
//! filters for later inputs. It assigns the new reader with `set_reader`.
//! Components must be ready to handle another stream as though newly constructed.
//!
//! - Implement `Tokenizer` and forward `reset` and `close` to the tokenizer base.
//!   Implement `end`, run the base end processing, set the final offset and
//!   finish the remaining attributes.
//! - Implement `TokenFilter` and forward `reset`, `end` and `close` to the input.
//!   Run the input's `end` before applying any final filter adjustments.
//! - A forwarding tokenizer must install the new input on its delegate each
//!   time it resets. In this sketch the base owns the active reader and passes
//!   a clone to the delegate.
//!
//! ```ignore
//! fn reset(&mut self) -> Result<()> {
//!     self.base.reset()?;
//!     self.delegate.set_reader(self.base.input.clone())?;
//!     self.delegate.reset()
//! }
//! ```
//!
//! The test helpers in `base_token_stream_test_case` check the stream protocol
//! for analyzers and their components. Use `check_random_data` to exercise
//! many inputs and expose reuse errors.
//!
//! ## Using attributes efficiently
//!
//! 1. Register the needed attributes during construction. Repeated registration
//!    is safe. The first implementation registered for a key retains that
//!    binding. Filters share the source's attributes, so requesting the same
//!    key in several components does not create separate values.
//! 2. Reuse attribute storage across all tokens in a document. Each successful
//!    `increment_token` updates the corresponding values. Read or copy them
//!    before the next advance overwrites them. A return value of `false`
//!    signals end of input.
//! 3. Avoid per-token registration and repeated type lookups. Access the
//!    prepared attributes directly and respect the lifetime of each borrow.
//! 4. Use `add_attribute_impl` to register an implementation and its bindings.
//!    Typed `get_attribute` returns `None` if the key or requested type is
//!    unavailable. Treat a missing required attribute as an error. For
//!    optional attributes, use `has_attribute` to skip unnecessary work.
//!
//! # Example chain
//!
//! The following example starts with whitespace tokenization, removes tokens
//! of two characters or fewer and adds a part-of-speech tag. The first stage
//! uses the existing analyzer. The later fragments illustrate custom components
//! and show only the methods relevant to each step.
//!
//! ## Splitting on whitespace
//!
//! A simple analyzer can return a bare tokenizer from `create_components`.
//!
//! ```ignore
//! fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
//!     Ok(TokenStreamComponents::new(WhitespaceTokenizer::new()?, None))
//! }
//! ```
//!
//! [`WhitespaceAnalyzer`](crate::analysis::common::analysis_impl::core::whitespace_analyzer::WhitespaceAnalyzer)
//! already supplies this chain. Its tokenizer provides a character term attribute.
//! Consume and print each term before the stream advances.
//!
//! ```no_run
//! use rlucene::analysis::common::analysis_impl::core::whitespace_analyzer::WhitespaceAnalyzer;
//! use rlucene::core::analysis::analyzer::Analyzer;
//! use rlucene::core::analysis::token_stream::TokenStream;
//! use rlucene::core::util::IOUtils;
//! use rlucene::core::util::close::Closeable;
//! use rlucene::core::util::error::lucene_error::Result;
//!
//! fn main() -> Result<()> {
//!     let text = "This is a demo of the new TokenStream API";
//!     let analyzer = WhitespaceAnalyzer::new();
//!     let mut stream = analyzer.token_stream_from_text("field", text.into())?;
//!     let result = (|| -> Result<()> {
//!         stream.reset()?;
//!         while stream.increment_token()? {
//!             println!("{}", stream.get_attribute_source());
//!         }
//!         stream.end()
//!     })();
//!     IOUtils::use_or_suppress_result(result, stream.close())
//! }
//! ```
//!
//! ```text
//! This
//! is
//! a
//! demo
//! of
//! the
//! new
//! TokenStream
//! API
//! ```
//!
//! ## Filtering by length
//!
//! Only `create_components` needs to change. Wrap the source in a length
//! filter with an inclusive minimum of three and maximum of `i32::MAX`.
//! A custom chain can be boxed as a `TokenStream` with `Attributes` storage.
//!
//! ```ignore
//! let source = WhitespaceTokenizer::new()?;
//! let limits = LengthFilter { min: 3, max: i32::MAX as usize };
//! let result = FilteringTokenFilter::new(source, limits);
//! let sink: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(result);
//! Ok(TokenStreamComponents::new(sink, None))
//! ```
//!
//! Only terms with at least three characters remain.
//!
//! ```text
//! This
//! demo
//! the
//! new
//! TokenStream
//! API
//! ```
//!
//! This sketch uses the crate's internal `FilteringTokenFilter`. The length
//! predicate reads the character term already supplied by the tokenizer. The
//! filter and consumer both use the same attribute storage, avoiding a lookup
//! or a second copy of the term each time.
//!
//! ```ignore
//! struct LengthFilter {
//!     min: usize,
//!     max: usize,
//! }
//!
//! impl FilteringTokenFilterBase for LengthFilter {
//!     fn accept<A: TokenStreamAttributes>(&self, attrs: &A) -> Result<bool> {
//!         let len = attrs.length()?;
//!         Ok((self.min..=self.max).contains(&len))
//!     }
//! }
//! ```
//!
//! The filter registers the position increment at construction. Its loop
//! advances the input and invokes `accept` for every token. It accounts for
//! rejected tokens exactly as in the stop filter example. The relevant methods
//! of a filtering stream look like this.
//!
//! ```ignore
//! fn increment_token(&mut self) -> Result<bool> {
//!     self.skipped_positions = 0;
//!     while self.base.input.increment_token()? {
//!         let attrs = self.base.input.get_attribute_source_mut();
//!         if self.sub.accept(attrs)? {
//!             if self.skipped_positions != 0 {
//!                 attrs.add_position_increment(self.skipped_positions)?;
//!             }
//!             return Ok(true);
//!         }
//!         self.skipped_positions += attrs.get_position_increment()?;
//!     }
//!     Ok(false) // The input is exhausted.
//! }
//!
//! fn reset(&mut self) -> Result<()> {
//!     self.base.reset()?;
//!     self.skipped_positions = 0;
//!     Ok(())
//! }
//!
//! fn end(&mut self) -> Result<()> {
//!     self.base.end()?;
//!     self.base.input.get_attribute_source_mut()
//!         .add_position_increment(self.skipped_positions)
//! }
//! ```
//!
//! ## Adding a custom attribute
//!
//! Define a trait for the information the new filter will provide. This example
//! stores one part of speech per token.
//!
//! ```ignore
//! #[derive(Clone, Copy, Debug, Default)]
//! enum PartOfSpeech {
//!     Noun, Verb, Adjective, Adverb, Pronoun, Preposition, Conjunction, Article,
//!     #[default]
//!     Unknown,
//! }
//!
//! trait PartOfSpeechAttribute: Attribute {
//!     fn set_part_of_speech(&mut self, pos: PartOfSpeech);
//!     fn part_of_speech(&self) -> PartOfSpeech;
//! }
//! ```
//!
//! Register the concrete type explicitly with an attribute binding. A type
//! can follow the convention of appending `Impl` to the trait name. Here,
//! `PartOfSpeechAttributeImpl` implements the state-management operations
//! of [`AttributeImpl`](crate::core::util::attribute_impl::AttributeImpl).
//! Clearing the token restores `Unknown` and copying it transfers the tag.
//!
//! ```ignore
//! #[derive(Clone, Default)]
//! struct PartOfSpeechAttributeImpl(PartOfSpeech);
//!
//! impl Attribute for PartOfSpeechAttributeImpl {}
//!
//! impl PartOfSpeechAttribute for PartOfSpeechAttributeImpl {
//!     fn set_part_of_speech(&mut self, pos: PartOfSpeech) {
//!         self.0 = pos;
//!     }
//!
//!     fn part_of_speech(&self) -> PartOfSpeech {
//!         self.0
//!     }
//! }
//!
//! impl AttributeImpl for PartOfSpeechAttributeImpl {
//!     type AttributeImpl = Self;
//!
//!     fn clear(&mut self) {
//!         self.0 = PartOfSpeech::Unknown;
//!     }
//!
//!     fn copy_to(&self, target: &mut Self) -> Result<()> {
//!         target.set_part_of_speech(self.0);
//!         Ok(())
//!     }
//! }
//!
//! impl TryClone for PartOfSpeechAttributeImpl {
//!     fn try_clone(&self) -> Result<Self> {
//!         Ok(self.clone())
//!     }
//! }
//! ```
//!
//! A `PartOfSpeechTaggingFilter` can register its attribute once during
//! construction and use a marker type to retrieve it. Reuse the character term
//! already in the stream. The filter's deliberately simple rule treats a term
//! starting with an uppercase letter as a noun and assigns `Unknown` otherwise.
//!
//! ```ignore
//! struct PosKey;
//!
//! input.get_attribute_source_mut().add_attribute_impl(
//!     PartOfSpeechAttributeImpl::default(),
//!     [AttributeBinding::custom::<PosKey>()],
//! );
//!
//! fn increment_token(&mut self) -> Result<bool> {
//!     if !self.input.increment_token()? {
//!         return Ok(false);
//!     }
//!     let attrs = self.input.get_attribute_source_mut();
//!     let pos = if attrs.length()? > 0 && attrs.buffer()?[0].is_uppercase() {
//!         PartOfSpeech::Noun
//!     } else {
//!         PartOfSpeech::Unknown
//!     };
//!     let tag = attrs.get_attribute_mut::<PartOfSpeechAttributeImpl>(AttributeKey::of::<PosKey>())
//!         .expect("registered by the tagging filter");
//!     tag.set_part_of_speech(pos);
//!     Ok(true)
//! }
//! ```
//!
//! Add the tagger after the length filter when creating the components.
//!
//! ```ignore
//! let source = WhitespaceTokenizer::new()?;
//! let limits = LengthFilter { min: 3, max: i32::MAX as usize };
//! let filtered = FilteringTokenFilter::new(source, limits);
//! let tagged = PartOfSpeechTaggingFilter::new(filtered);
//! let sink: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> = Box::new(tagged);
//! Ok(TokenStreamComponents::new(sink, None))
//! ```
//!
//! A consumer that prints only terms still sees the same six lines. Adding
//! the attribute leaves existing consumers unaffected. A consumer interested
//! in the tag can borrow it during each iteration.
//!
//! ```ignore
//! let mut stream = analyzer.token_stream_from_text("field", text.into())?;
//! let result = (|| -> Result<()> {
//!     stream.reset()?;
//!     while stream.increment_token()? {
//!         let attrs = stream.get_attribute_source();
//!         let tag = attrs.get_attribute::<PartOfSpeechAttributeImpl>(AttributeKey::of::<PosKey>())
//!             .expect("registered by the tagging filter");
//!         println!("{} {:?}", attrs, tag.part_of_speech());
//!     }
//!     stream.end()
//! })();
//! IOUtils::use_or_suppress_result(result, stream.close())?;
//! ```
//!
//! ```text
//! This Noun
//! demo Unknown
//! the Unknown
//! new Unknown
//! TokenStream Noun
//! API Noun
//! ```
//!
//! “This” is capitalized because it begins the sentence. The simple rule
//! therefore mislabels it. As an exercise, add an attribute and a filter that
//! identify the first token of a sentence. Have the tagger require both an
//! uppercase initial and a noninitial position in the sentence. This is still
//! only a heuristic. The attribute could start with the following operations.
//!
//! ```ignore
//! #[derive(Default)]
//! struct FirstTokenOfSentenceAttributeImpl(bool);
//!
//! impl FirstTokenOfSentenceAttributeImpl {
//!     fn set_first_token(&mut self, first: bool) {
//!         self.0 = first;
//!     }
//!
//!     fn first_token(&self) -> bool {
//!         self.0
//!     }
//!
//!     fn clear(&mut self) {
//!         self.0 = false;
//!     }
//! }
//! ```
//!
//! ## Chaining character filters
//!
//! Wrapping a reader to change its text can invalidate offsets into the original
//! input. Character filters preserve the mapping so highlighting still works.
//! Build the tokenizer in `create_components` and wrap the reader in
//! `init_reader`. This sketch assumes the custom tokenizer and both filters
//! have corresponding stream and `ReaderEnum` conversions. The current reader
//! enum needs explicit variants to dispatch offset correction for new filters.
//!
//! ```ignore
//! fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
//!     Ok(TokenStreamComponents::new(MyTokenizer::new()?, None))
//! }
//!
//! fn init_reader(&self, _field: &str, reader: ReaderEnum) -> ReaderEnum {
//!     let first = FirstCharFilter::new(reader);
//!     SecondCharFilter::new(first.into()).into()
//! }
//! ```

pub mod abstract_analysis_factory;
pub mod analyzer;
pub mod analyzer_wrapper;
pub mod caching_token_filter;
pub(crate) mod char_array_map;
pub mod char_array_set;
pub mod char_filter;
pub mod char_filter_factory;
pub(crate) mod character;
pub mod character_utils;
pub mod delegating_analyzer_wrapper;
pub mod dummy;
pub mod filtering_token_filter;
pub(crate) mod lower_case_filter;
pub mod pattern;
pub mod reader;
pub(crate) mod reusable_string_reader;
pub mod standard;
pub(crate) mod stop_filter;
pub mod stop_word_analyzer_base;
pub mod token_attributes;
pub mod token_filter;
pub mod token_filter_factory;
pub mod token_stream;
pub mod tokenizer;
pub mod tokenizer_factory;
pub mod util;
pub mod wordlist_loader;
