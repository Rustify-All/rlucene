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
use crate::analysis::common::analysis_impl::en::english_minimal_stem_filter_factory::EnglishMinimalStemFilterFactory;
use crate::analysis::common::analysis_impl::en::english_possessive_filter_factory::EnglishPossessiveFilterFactory;
use crate::analysis::common::analysis_impl::en::k_stem_filter_factory::KStemFilterFactory;
use crate::analysis::common::analysis_impl::boost::delimited_boost_token_filter_factory::DelimitedBoostTokenFilterFactory;
use crate::analysis::common::analysis_impl::charfilter::{
  html_strip_char_filter_factory::HTMLStripCharFilterFactory,
  mapping_char_filter_factory::MappingCharFilterFactory,
};
use crate::analysis::common::analysis_impl::cjk::{
  cjk_bigram_filter_factory::CJKBigramFilterFactory,
  cjk_width_char_filter_factory::CJKWidthCharFilterFactory,
  cjk_width_filter_factory::CJKWidthFilterFactory,
};
use crate::analysis::common::analysis_impl::classic::classic_filter_factory::ClassicFilterFactory;
use crate::analysis::common::analysis_impl::commongrams::common_grams_filter_factory::CommonGramsFilterFactory;
use crate::analysis::common::analysis_impl::commongrams::common_grams_query_filter_factory::CommonGramsQueryFilterFactory;
use crate::analysis::common::analysis_impl::classic::classic_tokenizer::ClassicTokenizer;
use crate::analysis::common::analysis_impl::classic::classic_tokenizer_factory::ClassicTokenizerFactory;
use crate::analysis::common::analysis_impl::core::{
  decimal_digit_filter_factory::DecimalDigitFilterFactory,
  flatten_graph_filter_factory::FlattenGraphFilterFactory,
  keyword_tokenizer_factory::KeywordTokenizerFactory, letter_tokenizer::LetterTokenizer,
  letter_tokenizer_factory::LetterTokenizerFactory,
  lower_case_filter_factory::LowerCaseFilterFactory, stop_filter_factory::StopFilterFactory,
  type_token_filter_factory::TypeTokenFilterFactory,
  upper_case_filter_factory::UpperCaseFilterFactory,
  whitespace_tokenizer_factory::WhitespaceTokenizerFactory,
};
use crate::analysis::common::analysis_impl::email::uax29_url_email_tokenizer::UAX29URLEmailTokenizer;
use crate::analysis::common::analysis_impl::email::uax29_url_email_tokenizer_factory::UAX29URLEmailTokenizerFactory;
use crate::analysis::common::analysis_impl::en::porter_stem_filter_factory::PorterStemFilterFactory;
use crate::analysis::common::analysis_impl::minhash::min_hash_filter_factory::MinHashFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::codepoint_count_filter_factory::CodepointCountFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::drop_if_flagged_filter_factory::DropIfFlaggedFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::fix_broken_offsets_filter_factory::FixBrokenOffsetsFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::keep_word_filter_factory::KeepWordFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::keyword_marker_filter_factory::KeywordMarkerFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::length_filter_factory::LengthFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::limit_token_count_filter_factory::LimitTokenCountFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::limit_token_offset_filter_factory::LimitTokenOffsetFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::limit_token_position_filter_factory::LimitTokenPositionFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::stemmer_override_filter_factory::StemmerOverrideFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::ascii_folding_filter_factory::ASCIIFoldingFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::capitalization_filter_factory::CapitalizationFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::date_recognizer_filter_factory::DateRecognizerFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::delimited_term_frequency_token_filter_factory::DelimitedTermFrequencyTokenFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::fingerprint_filter_factory::FingerprintFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::hyphenated_words_filter_factory::HyphenatedWordsFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::remove_duplicates_token_filter_factory::RemoveDuplicatesTokenFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::scandinavian_folding_filter_factory::ScandinavianFoldingFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::scandinavian_normalization_filter_factory::ScandinavianNormalizationFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::type_as_synonym_filter_factory::TypeAsSynonymFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::trim_filter_factory::TrimFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::truncate_token_filter_factory::TruncateTokenFilterFactory;
use crate::analysis::common::analysis_impl::ngram::{
  edge_n_gram_filter_factory::EdgeNGramFilterFactory,
  edge_n_gram_tokenizer_factory::EdgeNGramTokenizerFactory,
  n_gram_filter_factory::NGramFilterFactory,
  n_gram_tokenizer::{NGramTokenizer, NGramTokenizerBase},
  n_gram_tokenizer_factory::NGramTokenizerFactory,
};
use crate::analysis::common::analysis_impl::path::{
  path_hierarchy_tokenizer::PathHierarchyTokenizer,
  path_hierarchy_tokenizer_factory::PathHierarchyTokenizerFactory,
  reverse_path_hierarchy_tokenizer::ReversePathHierarchyTokenizer,
};
use crate::analysis::common::analysis_impl::pattern::pattern_capture_group_filter_factory::PatternCaptureGroupFilterFactory;
use crate::analysis::common::analysis_impl::pattern::pattern_replace_char_filter_factory::PatternReplaceCharFilterFactory;
use crate::analysis::common::analysis_impl::pattern::pattern_replace_filter_factory::PatternReplaceFilterFactory;
use crate::analysis::common::analysis_impl::pattern::pattern_tokenizer::PatternTokenizer;
use crate::analysis::common::analysis_impl::pattern::pattern_tokenizer_factory::PatternTokenizerFactory;
use crate::analysis::common::analysis_impl::pattern::pattern_typing_filter_factory::PatternTypingFilterFactory;
use crate::analysis::common::analysis_impl::pattern::simple_pattern_split_tokenizer::SimplePatternSplitTokenizer;
use crate::analysis::common::analysis_impl::pattern::simple_pattern_split_tokenizer_factory::SimplePatternSplitTokenizerFactory;
use crate::analysis::common::analysis_impl::pattern::simple_pattern_tokenizer::SimplePatternTokenizer;
use crate::analysis::common::analysis_impl::pattern::simple_pattern_tokenizer_factory::SimplePatternTokenizerFactory;
use crate::analysis::common::analysis_impl::payloads::delimited_payload_token_filter_factory::DelimitedPayloadTokenFilterFactory;
use crate::analysis::common::analysis_impl::payloads::numeric_payload_token_filter_factory::NumericPayloadTokenFilterFactory;
use crate::analysis::common::analysis_impl::payloads::token_offset_payload_token_filter_factory::TokenOffsetPayloadTokenFilterFactory;
use crate::analysis::common::analysis_impl::payloads::type_as_payload_token_filter_factory::TypeAsPayloadTokenFilterFactory;
use crate::analysis::common::analysis_impl::reverse::reverse_string_filter_factory::ReverseStringFilterFactory;
use crate::analysis::common::analysis_impl::shingle::fixed_shingle_filter_factory::FixedShingleFilterFactory;
use crate::analysis::common::analysis_impl::shingle::shingle_filter_factory::ShingleFilterFactory;
use crate::analysis::common::analysis_impl::util::elision_filter_factory::ElisionFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::concatenate_graph_filter_factory::ConcatenateGraphFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::word_delimiter_filter_factory::WordDelimiterFilterFactory;
use crate::analysis::common::analysis_impl::miscellaneous::word_delimiter_graph_filter_factory::WordDelimiterGraphFilterFactory;
use crate::analysis::common::analysis_impl::synonym::word2vec::word2vec_synonym_filter_factory::Word2VecSynonymFilterFactory;
use crate::analysis::common::analysis_impl::synonym::synonym_filter_factory::SynonymFilterFactory;
use crate::analysis::common::analysis_impl::synonym::synonym_graph_filter_factory::SynonymGraphFilterFactory;
use crate::core::analysis::abstract_analysis_factory::AbstractAnalysisFactory;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::char_filter_factory::CharFilterFactory;
use crate::core::analysis::reader::{Reader, ReaderEnum};
use crate::core::analysis::standard::{
  standard_tokenizer::StandardTokenizer, standard_tokenizer_factory::StandardTokenizerFactory,
};
use crate::core::analysis::token_filter_factory::TokenFilterFactory;
use crate::core::analysis::token_stream::{AnalyzerTokenStreams, TokenStream};
use crate::core::analysis::tokenizer_factory::TokenizerFactory;
use crate::core::analysis::util::char_tokenizer::CharTokenizer;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::{LuceneErrorKind, Result};
use crate::core::util::resource_loader_aware::ResourceLoaderAware;
use crate::core::util::version::LATEST;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  check_random_data_with_options, new_attribute_factory,
};
use crate::test_framework::core::analysis::mock_tokenizer::MockTokenizer;
use crate::test_framework::core::util::lucene_test_case::random;
use crate::test_framework::core::util::string_mock_resource_loader::StringMockResourceLoader;
use rand::rngs::StdRng;
use std::collections::HashMap;
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestFactories;

// Try each listed factory with only the compatibility version. Once initialization succeeds, the
// resulting analyzer should accept random data.
#[test]
#[cfg_attr(not(feature = "nightly"), ignore = "nightly")]
fn test() -> Result<()> {
  do_test_tokenizer(initialize(EdgeNGramTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(KeywordTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(LetterTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(NGramTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(PathHierarchyTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(PathHierarchyTokenizerFactory::new_reverse)?)?;
  do_test_tokenizer(initialize(ClassicTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(StandardTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(UAX29URLEmailTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(PatternTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(SimplePatternSplitTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(SimplePatternTokenizerFactory::new)?)?;
  do_test_tokenizer(initialize(WhitespaceTokenizerFactory::new)?)?;

  do_test_token_filter(initialize(CJKBigramFilterFactory::new)?)?;
  do_test_token_filter(initialize(CJKWidthFilterFactory::new)?)?;
  do_test_token_filter(initialize(DecimalDigitFilterFactory::new)?)?;
  do_test_token_filter(initialize(FlattenGraphFilterFactory::new)?)?;
  do_test_token_filter(initialize(EnglishMinimalStemFilterFactory::new)?)?;
  do_test_token_filter(initialize(EnglishPossessiveFilterFactory::new)?)?;
  do_test_token_filter(initialize(KStemFilterFactory::new)?)?;
  do_test_token_filter(initialize(PorterStemFilterFactory::new)?)?;
  do_test_token_filter(initialize(FixedShingleFilterFactory::new)?)?;
  do_test_token_filter(initialize(ShingleFilterFactory::new)?)?;
  do_test_token_filter(initialize(EdgeNGramFilterFactory::new)?)?;
  do_test_token_filter(inform(initialize(ElisionFilterFactory::new)?)?)?;
  do_test_token_filter(initialize(LowerCaseFilterFactory::new)?)?;
  do_test_token_filter(initialize(CodepointCountFilterFactory::new)?)?;
  do_test_token_filter(initialize(FixBrokenOffsetsFilterFactory::new)?)?;
  do_test_token_filter(initialize(DropIfFlaggedFilterFactory::new)?)?;
  // Resource loading selects a pass-through or filtering factory. Exercise the selected concrete
  // stream with the same randomized checks.
  if let Some(factory) = inform(initialize(KeepWordFilterFactory::new)?)? {
    factory.with_factory(
      |f| do_test_token_filter(Some(f)),
      |f| do_test_token_filter(Some(f)),
    )?;
  }
  if let Some(factory) = inform(initialize(KeywordMarkerFilterFactory::new)?)? {
    // The pattern and the word set are independent. The factory can install either, both, or
    // neither.
    factory.with_factory(
      |f| do_test_token_filter(Some(f)),
      |f| do_test_token_filter(Some(f)),
      |f| do_test_token_filter(Some(f)),
      |f| do_test_token_filter(Some(f)),
    )?;
  }
  if let Some(factory) = inform(initialize(StemmerOverrideFilterFactory::new)?)? {
    factory.with_factory(
      |f| do_test_token_filter(Some(f)),
      |f| do_test_token_filter(Some(f)),
    )?;
  }
  do_test_token_filter(initialize(LengthFilterFactory::new)?)?;
  do_test_token_filter(initialize(LimitTokenCountFilterFactory::new)?)?;
  do_test_token_filter(initialize(LimitTokenOffsetFilterFactory::new)?)?;
  do_test_token_filter(initialize(LimitTokenPositionFilterFactory::new)?)?;
  do_test_token_filter(initialize(ASCIIFoldingFilterFactory::new)?)?;
  do_test_token_filter(initialize(CapitalizationFilterFactory::new)?)?;
  do_test_token_filter(initialize(DateRecognizerFilterFactory::new)?)?;
  // Initialize both numeric suffix filters, but skip random input. Arbitrary text after the
  // delimiter can be an invalid frequency or boost.
  let _ = initialize(DelimitedTermFrequencyTokenFilterFactory::new)?;
  let _ = initialize(DelimitedBoostTokenFilterFactory::new)?;
  do_test_token_filter(initialize(DelimitedPayloadTokenFilterFactory::new_float)?)?;
  do_test_token_filter(initialize(NumericPayloadTokenFilterFactory::new)?)?;
  do_test_token_filter(initialize(TokenOffsetPayloadTokenFilterFactory::new)?)?;
  do_test_token_filter(initialize(TypeAsPayloadTokenFilterFactory::new)?)?;
  do_test_token_filter(initialize(FingerprintFilterFactory::new)?)?;
  do_test_token_filter(initialize(HyphenatedWordsFilterFactory::new)?)?;
  do_test_token_filter(initialize(RemoveDuplicatesTokenFilterFactory::new)?)?;
  do_test_token_filter(initialize(ScandinavianFoldingFilterFactory::new)?)?;
  do_test_token_filter(initialize(ScandinavianNormalizationFilterFactory::new)?)?;
  do_test_token_filter(initialize(TypeAsSynonymFilterFactory::new)?)?;
  do_test_token_filter(initialize(TrimFilterFactory::new)?)?;
  do_test_token_filter(initialize(TruncateTokenFilterFactory::new)?)?;
  do_test_token_filter(initialize(MinHashFilterFactory::new)?)?;
  do_test_token_filter(initialize(NGramFilterFactory::new)?)?;
  do_test_token_filter(initialize(ClassicFilterFactory::new)?)?;
  do_test_token_filter(inform(initialize(CommonGramsFilterFactory::new)?)?)?;
  do_test_token_filter(inform(initialize(CommonGramsQueryFilterFactory::new)?)?)?;
  do_test_token_filter(initialize(PatternCaptureGroupFilterFactory::new)?)?;
  do_test_token_filter(initialize(PatternReplaceFilterFactory::new)?)?;
  do_test_token_filter(initialize(ConcatenateGraphFilterFactory::new)?)?;
  do_test_token_filter(inform(initialize(WordDelimiterFilterFactory::new)?)?)?;
  do_test_token_filter(inform(initialize(WordDelimiterGraphFilterFactory::new)?)?)?;
  do_test_token_filter(inform(initialize(PatternTypingFilterFactory::new)?)?)?;
  do_test_token_filter(initialize(ReverseStringFilterFactory::new)?)?;
  do_test_token_filter(inform(initialize(StopFilterFactory::new)?)?)?;
  do_test_token_filter(inform(initialize(SynonymFilterFactory::new)?)?)?;
  do_test_token_filter(inform(initialize(SynonymGraphFilterFactory::new)?)?)?;
  do_test_token_filter(inform(initialize(Word2VecSynonymFilterFactory::new)?)?)?;
  do_test_token_filter(inform(initialize(TypeTokenFilterFactory::new)?)?)?;
  do_test_token_filter(initialize(UpperCaseFilterFactory::new)?)?;
  do_test_char_filter(initialize(CJKWidthCharFilterFactory::new)?)?;
  do_test_char_filter(initialize(HTMLStripCharFilterFactory::new)?)?;
  do_test_char_filter(initialize(PatternReplaceCharFilterFactory::new)?)?;
  do_test_char_filter(inform(initialize(MappingCharFilterFactory::new)?)?)?;
  Ok(())
}

fn do_test_tokenizer<T>(factory: Option<T>) -> Result<()>
where
  T: TokenizerFactory + Send + Sync + 'static,
  T::Stream: Into<AnalyzerTokenStreams>,
{
  if let Some(factory) = factory {
    // Use the tokenizer directly, with no extra filters.
    FactoryAnalyzer::new(factory, (), NoCharFilter).check()?;
  }
  Ok(())
}

fn do_test_token_filter<F>(factory: Option<F>) -> Result<()>
where
  F: TokenFilterFactory + Send + Sync + 'static,
  F::Stream<MockTokenizer<StdRng>>: TokenStream<Attrs = Attributes> + Send + Sync + 'static,
{
  if let Some(factory) = factory {
    // Exercise the token filter after the test tokenizer.
    FactoryAnalyzer::new(AssertingTokenizer, factory, ()).check()?;
  }
  Ok(())
}

fn do_test_char_filter<F>(factory: Option<F>) -> Result<()>
where
  F: CharFilterFactory + 'static,
  F::Output<ReaderEnum>: Into<ReaderEnum>,
{
  if let Some(factory) = factory {
    // Apply the character filter before the test tokenizer.
    FactoryAnalyzer::new(AssertingTokenizer, (), factory).check()?;
  }
  Ok(())
}

// Omit factory-specific options so factories with defaults can initialize.
fn initialize<F, C>(constructor: C) -> Result<Option<F>>
where
  C: FnOnce(&mut HashMap<String, String>) -> Result<F>,
{
  let mut args = HashMap::from([(
    AbstractAnalysisFactory::LUCENE_MATCH_VERSION_PARAM.to_owned(),
    LATEST.to_string(),
  )]);
  match constructor(&mut args) {
    Ok(factory) => Ok(Some(factory)),
    // The factory may require arguments we did not provide.
    Err(e) if matches!(e.kind(), LuceneErrorKind::IllegalArgument(_)) => Ok(None),
    Err(e) => Err(e),
  }
}

fn inform<F: ResourceLoaderAware>(factory: Option<F>) -> Result<Option<F::Loaded>> {
  let Some(factory) = factory else {
    return Ok(None);
  };
  // The mock resource is empty. A factory that needs real data can reject it during loading.
  match factory.inform(&StringMockResourceLoader::new("")) {
    Ok(loaded) => Ok(Some(loaded)),
    Err(e)
      if matches!(
        e.kind(),
        LuceneErrorKind::Io { .. } | LuceneErrorKind::IllegalArgument(_)
      ) =>
    {
      Ok(None)
    },
    Err(e) => Err(e),
  }
}

// Adapt the factories to the analyzer interface used by the randomized checks.
struct AssertingTokenizer;

impl TokenizerFactory for AssertingTokenizer {
  type Stream = MockTokenizer<StdRng>;

  fn create_with_att(&self, att: Attributes) -> Result<Self::Stream> {
    Ok(MockTokenizer::with_att(random(), att))
  }
}

// Use a custom sink for bare tokenizers without a dedicated stream variant.
impl From<CharTokenizer<LetterTokenizer>> for AnalyzerTokenStreams {
  fn from(tokenizer: CharTokenizer<LetterTokenizer>) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}

impl<S: NGramTokenizerBase + Send + Sync + 'static> From<NGramTokenizer<S>>
  for AnalyzerTokenStreams
{
  fn from(tokenizer: NGramTokenizer<S>) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}

// The built-in Classic and URL/email variants include the analyzer filters. Box the bare
// tokenizers here so these checks exercise only the output of the tokenizer factories.
impl From<ClassicTokenizer> for AnalyzerTokenStreams {
  fn from(tokenizer: ClassicTokenizer) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}
impl From<StandardTokenizer> for AnalyzerTokenStreams {
  fn from(tokenizer: StandardTokenizer) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}
impl From<UAX29URLEmailTokenizer> for AnalyzerTokenStreams {
  fn from(tokenizer: UAX29URLEmailTokenizer) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}
impl From<PatternTokenizer> for AnalyzerTokenStreams {
  fn from(tokenizer: PatternTokenizer) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}
impl From<SimplePatternSplitTokenizer> for AnalyzerTokenStreams {
  fn from(tokenizer: SimplePatternSplitTokenizer) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}
impl From<SimplePatternTokenizer> for AnalyzerTokenStreams {
  fn from(tokenizer: SimplePatternTokenizer) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}
impl From<PathHierarchyTokenizer> for AnalyzerTokenStreams {
  fn from(tokenizer: PathHierarchyTokenizer) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}

impl From<ReversePathHierarchyTokenizer> for AnalyzerTokenStreams {
  fn from(tokenizer: ReversePathHierarchyTokenizer) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}

impl From<MockTokenizer<StdRng>> for AnalyzerTokenStreams {
  fn from(tokenizer: MockTokenizer<StdRng>) -> Self {
    Self::Custom(Box::new(tokenizer))
  }
}

struct NoCharFilter;

impl CharFilterFactory for NoCharFilter {
  type Output<R: Reader> = R;
  type Normalized<R: Reader> = R;

  fn create<R: Reader>(&self, input: R) -> R {
    input
  }

  fn normalize<R: Reader>(&self, input: R) -> R {
    input
  }
}

struct FactoryAnalyzer<T, F, C> {
  tokenizer: T,
  token_filter: F,
  char_filter: C,
  stored_value: AnalyzerStoredValue,
}

impl<T, F, C> FactoryAnalyzer<T, F, C> {
  fn new(tokenizer: T, token_filter: F, char_filter: C) -> Self {
    Self {
      tokenizer,
      token_filter,
      char_filter,
      stored_value: AnalyzerStoredValue::new(),
    }
  }

  fn check(self) -> Result<()>
  where
    Self: Analyzer + 'static,
  {
    let a = Arc::new(self);
    check_random_data_with_options(&mut random(), &a, 3, 20, false, false)?;
    Arc::into_inner(a).expect("released analyzer").close()
  }
}

impl<T, C> Analyzer for FactoryAnalyzer<T, (), C>
where
  T: TokenizerFactory + Send + Sync,
  T::Stream: Into<AnalyzerTokenStreams>,
  C: CharFilterFactory,
  C::Output<ReaderEnum>: Into<ReaderEnum>,
{
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tf = self.tokenizer.create_with_att(new_attribute_factory()?)?;
    Ok(TokenStreamComponents::new(tf, None))
  }

  fn init_reader(&self, _field_name: &str, reader: ReaderEnum) -> ReaderEnum {
    self.char_filter.create(reader).into()
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

impl<F> Analyzer for FactoryAnalyzer<AssertingTokenizer, F, ()>
where
  F: TokenFilterFactory + Send + Sync,
  F::Stream<MockTokenizer<StdRng>>: TokenStream<Attrs = Attributes> + Send + Sync + 'static,
{
  fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
    let tf = self.tokenizer.create_with_att(new_attribute_factory()?)?;
    let filtered = self.token_filter.create(tf);
    Ok(TokenStreamComponents::new(
      AnalyzerTokenStreams::Custom(Box::new(filtered)),
      None,
    ))
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }
}

impl<T, F, C> Closeable for FactoryAnalyzer<T, F, C> {
  fn close(&mut self) -> Result<()> {
    self.stored_value.close()
  }
}
