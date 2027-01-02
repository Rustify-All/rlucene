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

use crate::core::analysis::analyzer::{
  Analyzer, AnalyzerStoredValue, DEFAULT_OFFSET_GAP, TokenStreamComponents,
};
use crate::core::analysis::reader::ReaderEnum;
use crate::core::analysis::token_stream::{NormalizeTokenStream, TokenStream};
use crate::core::util::attribute_source::Attributes;
use crate::core::util::automation::character_run_automaton::CharacterRunAutomaton;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::new_attribute_factory;
use crate::test_framework::core::analysis::mock_fixed_length_payload_filter::MockFixedLengthPayloadFilter;
use crate::test_framework::core::analysis::mock_lower_case_filter::MockLowerCaseFilter;
pub(crate) use crate::test_framework::core::analysis::mock_token_filter::MockTokenFilter;
#[allow(unused_imports)]
pub(crate) use crate::test_framework::core::analysis::mock_token_filter::{
  EMPTY_STOPSET, ENGLISH_STOPSET,
};
#[allow(unused_imports)]
pub(crate) use crate::test_framework::core::analysis::mock_tokenizer::{
  DEFAULT_MAX_TOKEN_LENGTH, MockTokenizer, SIMPLE, WHITESPACE,
};
use crate::test_framework::core::analysis::mock_variable_length_payload_filter::MockVariableLengthPayloadFilter;
use crate::test_framework::core::util::lucene_test_case::rarely;
use parking_lot::Mutex;
use rand::prelude::StdRng;
use rand::{Rng, RngExt, SeedableRng};
use std::collections::HashMap;
use std::sync::Arc;

/// Analyzer for testing consumers of token streams, such as query parsers
/// and analyzer wrappers. Configure the tokenizer and stop-word automata to
/// model whitespace, simple or keyword analysis.
///
/// - [`MockTokenizer`] checks the order of stream operations by default.
///   [`MockAnalyzer::set_enable_checks`] controls these workflow checks.
/// - The analyzer occasionally adds a payload filter. It remembers the choice
///   for each field name, including the choice of no payloads. A fixed length
///   is reused for that field, while a variable length is drawn per token.
///   Both filters generate fresh random bytes for each token.
pub struct MockAnalyzer {
  run_automaton: CharacterRunAutomaton,
  lower_case: bool,
  filter: CharacterRunAutomaton,
  position_increment_gap: i32,
  offset_gap: Option<i32>,
  random: Arc<Mutex<StdRng>>,
  tokenizer_random: Mutex<StdRng>,
  previous_mappings: Mutex<HashMap<String, i32>>,
  enable_checks: bool,
  max_token_length: i32,
  stored_value: AnalyzerStoredValue,
}
impl MockAnalyzer {
  /// Creates a lowercasing whitespace analyzer that keeps stop words.
  /// Calls [`Self::with_automaton`] with `WHITESPACE` and lowercasing enabled.
  pub fn new<R>(random: &mut R) -> MockAnalyzer
  where
    R: Rng + ?Sized,
  {
    Self::with_automaton(random, WHITESPACE.clone(), true)
  }

  /// Calls [`Self::with_filter`] with the given tokenizer automaton and
  /// lowercasing option, using the empty stop set.
  pub fn with_automaton<R>(
    random: &mut R,
    run_automaton: CharacterRunAutomaton,
    lower_case: bool,
  ) -> MockAnalyzer
  where
    R: Rng + ?Sized,
  {
    Self::with_filter(random, run_automaton, lower_case, EMPTY_STOPSET.clone())
  }
  /// Builds an analyzer with separate automata for tokenization and filtering.
  ///
  /// - `random` seeds the analyzer's payload decisions and tokenizer reads.
  /// - `run_automaton` describes token text, for example `[a-zA-Z]+`.
  /// - `lower_case` enables lowercasing in the tokenizer.
  /// - `filter` accepts the terms to remove, such as stop words.
  pub fn with_filter<R>(
    random: &mut R,
    run_automaton: CharacterRunAutomaton,
    lower_case: bool,
    filter: CharacterRunAutomaton,
  ) -> MockAnalyzer
  where
    R: Rng + ?Sized,
  {
    // Avoid sharing the caller's random generator. Seed independent
    // generators for analyzer decisions and tokenizer reads.
    let analyzer_seed = random.random();
    let mut tokenizer_seed_source = StdRng::seed_from_u64(analyzer_seed);
    let tokenizer_seed = tokenizer_seed_source.random();
    MockAnalyzer {
      run_automaton,
      lower_case,
      filter,
      position_increment_gap: 0,
      offset_gap: None,
      random: Arc::new(Mutex::new(StdRng::seed_from_u64(analyzer_seed))),
      tokenizer_random: Mutex::new(StdRng::seed_from_u64(tokenizer_seed)),
      previous_mappings: Mutex::new(HashMap::new()),
      enable_checks: true,
      max_token_length: DEFAULT_MAX_TOKEN_LENGTH,
      stored_value: AnalyzerStoredValue::per_field(),
    }
  }

  fn next_tokenizer_random(&self) -> StdRng {
    StdRng::seed_from_u64(self.tokenizer_random.lock().random())
  }

  fn maybe_payload<TS>(
    &self,
    stream: TS,
    field_name: &str,
  ) -> Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>
  where
    TS: TokenStream<Attrs = Attributes> + Send + Sync + 'static,
  {
    let mut previous_mappings = self.previous_mappings.lock();
    let val = match previous_mappings.get(field_name) {
      Some(val) => *val,
      None => {
        let mut val = -1; // no payloads
        let mut random = self.random.lock();
        if rarely(&mut *random) {
          val = match random.random_range(0..3) {
            0 => -1,                         // no payloads
            1 => i32::MAX,                   // variable length payload
            2 => random.random_range(0..12), // fixed length payload
            _ => unreachable!(),
          };
        }
        if cfg!(feature = "test_log_verbose") {
          if val == i32::MAX {
            println!("MockAnalyzer: field={field_name} gets variable length payloads");
          } else if val != -1 {
            println!("MockAnalyzer: field={field_name} gets fixed length={val} payloads");
          }
        }
        previous_mappings.insert(field_name.to_string(), val); // Reuse the policy for this field.
        val
      },
    };

    if val == -1 {
      Box::new(stream)
    } else if val == i32::MAX {
      Box::new(MockVariableLengthPayloadFilter::new(
        self.random.clone(),
        stream,
      ))
    } else {
      Box::new(MockFixedLengthPayloadFilter::new(
        self.random.clone(),
        stream,
        val as usize,
      ))
    }
  }

  pub fn set_position_increment_gap(&mut self, position_increment_gap: i32) {
    self.position_increment_gap = position_increment_gap;
  }
  /// Set a new offset gap which will then be added to the offset when several fields with the same
  /// name are indexed
  ///
  /// # Parameters
  ///
  /// - `offset_gap` - The offset gap that should be used.
  pub fn set_offset_gap(&mut self, offset_gap: i32) {
    self.offset_gap = Some(offset_gap);
  }
  /// Enables or disables workflow checks for newly created tokenizers.
  /// Leave these enabled for consumers that follow the token stream protocol.
  pub fn set_enable_checks(&mut self, enable_checks: bool) {
    self.enable_checks = enable_checks;
  }
  /// Sets the length limit for newly created tokenizers, measured in Rust
  /// `char` values. Token offsets are measured in UTF-16 code units.
  pub fn set_max_token_length(&mut self, length: i32) {
    self.max_token_length = length;
  }
}
impl Analyzer for MockAnalyzer {
  fn create_components(&self, field: &str) -> Result<TokenStreamComponents> {
    // Vary the attribute bindings when building a component chain, then use that tokenizer for
    // the lifetime of the reusable stream.
    let mut tokenizer = MockTokenizer::with_automaton_and_att(
      self.next_tokenizer_random(),
      new_attribute_factory()?,
      self.run_automaton.clone(),
      self.lower_case,
      self.max_token_length,
    );
    tokenizer.set_enable_checks(self.enable_checks);
    let filt = MockTokenFilter::new(tokenizer, self.filter.clone());
    let v = MockFilterWrap::new(filt);
    Ok(TokenStreamComponents::new(
      self.maybe_payload(v, field),
      None,
    ))
  }

  fn normalize_from_ts(
    &self,
    _field_name: &str,
    in_: NormalizeTokenStream,
  ) -> Result<NormalizeTokenStream> {
    if self.lower_case {
      Ok(
        (Box::new(MockLowerCaseFilter::new(in_))
          as Box<dyn TokenStream<Attrs = Attributes> + Send + Sync>)
          .into(),
      )
    } else {
      Ok(in_)
    }
  }

  fn stored_value(&self) -> &AnalyzerStoredValue {
    &self.stored_value
  }

  fn get_position_increment_gap(&self, field_name: &str) -> i32 {
    let _ = field_name;
    self.position_increment_gap
  }
  /// Returns the gap between offsets of successive values of a field.
  /// All field names share the configured gap or, if unset, the default.
  fn get_offset_gap(&self, _field_name: &str) -> i32 {
    self.offset_gap.unwrap_or(DEFAULT_OFFSET_GAP)
  }
}

crate::impl_analyzer_close!(MockAnalyzer);

pub struct MockFilterWrap<TS>
where
  TS: TokenStream,
{
  filter: MockTokenFilter<TS>,
}
impl<TS> MockFilterWrap<TS>
where
  TS: TokenStream,
{
  pub fn new(filter: MockTokenFilter<TS>) -> Self {
    Self { filter }
  }
}

impl<TS> crate::core::util::close::Closeable for MockFilterWrap<TS>
where
  TS: TokenStream,
{
  fn close(&mut self) -> Result<()> {
    crate::core::util::close::Closeable::close(&mut self.filter)
  }
}

impl<TS> TokenStream for MockFilterWrap<TS>
where
  TS: TokenStream,
{
  type Attrs = TS::Attrs;

  fn increment_token(&mut self) -> Result<bool> {
    self.filter.increment_token()
  }

  fn end(&mut self) -> Result<()> {
    self.filter.end()
  }

  fn default_end(&mut self) -> Result<()> {
    self.filter.default_end()
  }

  fn reset(&mut self) -> Result<()> {
    self.filter.reset()
  }

  fn default_reset(&mut self) -> Result<()> {
    self.filter.default_end()
  }

  fn get_attribute_source(&self) -> &Self::Attrs {
    self.filter.get_attribute_source()
  }

  fn get_attribute_source_mut(&mut self) -> &mut Self::Attrs {
    self.filter.get_attribute_source_mut()
  }

  fn set_reader(&mut self, input: ReaderEnum) -> Result<()> {
    self.filter.set_reader(input)
  }
}
