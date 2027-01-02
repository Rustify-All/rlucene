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
//! Helpers for testing analyzers and token streams.
//!
//! Use these assertions for analysis components, especially in conjunction with
//! [`MockAnalyzer`](super::mock_analyzer::MockAnalyzer) or
//! [`MockTokenizer`](super::mock_tokenizer::MockTokenizer). They check the
//! consumption protocol and token attributes to catch errors that checking
//! term text alone would miss.

use crate::analysis::common::analysis_impl::miscellaneous::concatenate_graph_filter::BytesRefBuilderTermAttributeImpl;
use crate::core::analysis::analyzer::{Analyzer, AnalyzerEnum};
use crate::core::analysis::reader::{ReaderEnum, StringReader};
use crate::core::analysis::token_attributes::packed_token_attribute_impl::PackedTokenAttribute;
use crate::core::analysis::token_attributes::{
  char_term_attribute, flags_attribute, keyword_attribute, offset_attribute, payload_attribute,
  position_increment_attribute, position_length_attribute, term_to_bytes_ref_attribute,
  type_attribute,
};
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::token_stream_to_automaton::{POS_SEP, TokenStreamToAutomaton};
use crate::core::document::document::Document;
use crate::core::document::field::Field;
use crate::core::document::field_type::FieldType;
use crate::core::document::fields::Fields;
use crate::core::document::text_field::TYPE_NOT_STORED;
use crate::core::index::BytesRef;
use crate::core::index::bytes_ref_builder::BytesRefBuilder;
use crate::core::index::index_options::IndexOptions;
use crate::core::index::indexable_field_type::IndexableFieldType;
use crate::core::search::boost_attribute;
use crate::core::store::directory::DirEnum;
use crate::core::util::attribute::Attribute;
use crate::core::util::attribute_impl::AttributeImpl;
use crate::core::util::attribute_source::{
  AttributeBinding, AttributeKey, AttributeSource, Attributes,
};
use crate::core::util::clone::TryClone;
use crate::core::util::close::{Closeable, CloseableRef};
use crate::core::util::error::lucene_error::{LuceneError, Result};
use crate::core::util::fst_impl::util::Util;
use crate::core::util::io_utils::IOUtils;
use crate::test_framework::core::analysis::mock_char_filter::MockCharFilter;
use crate::test_framework::core::analysis::mock_reader_wrapper::MockReaderWrapper;
use crate::test_framework::core::analysis::mock_tokenizer::{
  DEFAULT_MAX_TOKEN_LENGTH, MockTokenizer, WHITESPACE,
};
use crate::test_framework::core::index::random_index_writer::RandomIndexWriter;
use crate::test_framework::core::util::automaton::automaton_test_util::AutomatonTestUtil;
use crate::test_framework::core::util::lucene_test_case::{
  create_temp_dir_with_prefix, new_fs_directory, random_from_seed, rarely,
};
use crate::test_framework::core::util::test_util::TestUtil;
use rand::rngs::StdRng;
use rand::{Rng, RngExt};
use std::collections::{HashMap, HashSet};
use std::fmt::Display;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::{Arc, Barrier};
use std::thread;

#[allow(dead_code)] // for quick search
struct BaseTokenStreamTestCase;

/// Builds a case-preserving whitespace tokenizer with randomized attribute bindings and installs
/// the given reader.
pub(crate) fn whitespace_mock_tokenizer(reader: StringReader) -> Result<MockTokenizer<StdRng>> {
  let mut tokenizer = MockTokenizer::with_automaton_and_att(
    crate::test_framework::core::util::lucene_test_case::random(),
    new_attribute_factory()?,
    WHITESPACE.clone(),
    false,
    DEFAULT_MAX_TOKEN_LENGTH,
  );
  tokenizer.set_reader(reader.into())?;
  Ok(tokenizer)
}

/// Randomly choose default token attributes, a test token with packed attributes, or an initially
/// empty source. This exercises different ways of supplying the same interfaces.
pub fn new_attribute_factory() -> Result<Attributes> {
  let mut random = crate::test_framework::core::util::lucene_test_case::random();
  match random.random_range(0..3) {
    0 => crate::core::analysis::token_stream::default_attribute(),
    1 => super::token::new().map(Into::into),
    _ => Ok(Attributes::new()),
  }
}

/// Records whether the attribute was cleared so tests can verify that
/// `clear_attributes` was called correctly.
pub trait CheckClearAttributesAttribute: AttributeImpl {
  const ATTRIBUTE_NAME: &'static str = NAME;

  fn get_and_reset_clear_called(&mut self) -> bool;
}

pub const NAME: &str = "CheckClearAttributesAttribute";
/// Tracks calls to `clear_attributes` for token stream assertions.
pub struct CheckClearAttributesAttributeImpl {
  clear_called: bool,
}
impl Default for CheckClearAttributesAttributeImpl {
  fn default() -> Self {
    Self::new()
  }
}

impl CheckClearAttributesAttributeImpl {
  pub fn new() -> Self {
    CheckClearAttributesAttributeImpl {
      clear_called: false,
    }
  }
}

impl Attribute for CheckClearAttributesAttributeImpl {}

impl TryClone for CheckClearAttributesAttributeImpl {
  fn try_clone(&self) -> Result<Self> {
    Ok(self.clone())
  }
}

impl AttributeImpl for CheckClearAttributesAttributeImpl {
  fn clear(&mut self) {
    self.clear_called = true;
  }

  type AttributeImpl = CheckClearAttributesAttributeImpl;

  fn copy_to(&self, other: &mut Self::AttributeImpl) -> Result<()> {
    other.clear();
    Ok(())
  }
}

impl Clone for CheckClearAttributesAttributeImpl {
  fn clone(&self) -> Self {
    Self {
      clear_called: self.clear_called,
    }
  }
}

impl CheckClearAttributesAttribute for CheckClearAttributesAttributeImpl {
  fn get_and_reset_clear_called(&mut self) -> bool {
    let v = self.clear_called;
    self.clear_called = false;
    v
  }
}

/// Attribute inspection available to token stream assertions.
pub trait TestTokenStreamAttributes: Attribute + Display {
  /// Checks that the character term and its byte representation share an implementation. The
  /// default is sufficient for a single packed token that supplies both interfaces.
  fn assert_term_attribute_identity(&self) {}

  /// Packed tokens already track clear calls. Empty streams need a separate marker.
  fn ensure_check_clear_attribute(&mut self) {}

  /// Reports and resets the flag that tracks attribute clearing.
  fn get_and_reset_clear_called(&mut self) -> Result<bool>;
}

impl TestTokenStreamAttributes for Attributes {
  fn assert_term_attribute_identity(&self) {
    // Graph concatenation writes directly to its own byte builder. Only ordinary character-based
    // streams require a shared implementation for these two keys.
    if self
      .get_attribute::<BytesRefBuilderTermAttributeImpl>(AttributeKey::TermToBytesRef)
      .is_none()
    {
      assert!(
        self.shares_implementation(AttributeKey::CharTerm, AttributeKey::TermToBytesRef),
        "TermToBytesRefAttribute must be implemented by the same instance"
      );
    }
  }

  fn ensure_check_clear_attribute(&mut self) {
    if !self.has_attributes() {
      self.add_attribute_impl(
        CheckClearAttributesAttributeImpl::new(),
        [AttributeBinding::custom::<CheckClearAttributesAttributeImpl>()],
      );
    }
  }

  fn get_and_reset_clear_called(&mut self) -> Result<bool> {
    if let Some(marker) =
      self.get_attribute_mut::<CheckClearAttributesAttributeImpl>(AttributeKey::of::<
        CheckClearAttributesAttributeImpl,
      >())
    {
      return Ok(marker.get_and_reset_clear_called());
    }
    Attributes::get_and_reset_clear_called(self)
  }
}

impl TestTokenStreamAttributes for PackedTokenAttribute {
  fn get_and_reset_clear_called(&mut self) -> Result<bool> {
    Ok(CheckClearAttributesAttribute::get_and_reset_clear_called(
      self,
    ))
  }
}

// With graph_offsets_are_correct, all tokens leaving position X must share
// a start offset and all tokens arriving at position Y must share an end offset.
#[allow(clippy::too_many_arguments)]
fn assert_token_stream_contents<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
  final_pos_inc: Option<i32>,
  keyword_atts: Option<&[bool]>,
  graph_offsets_are_correct: bool,
  payloads: Option<&[Option<Vec<u8>>]>,
  flags: Option<&[i32]>,
  boost: Option<&[f32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  let (
    offset_att,
    type_att,
    pos_incr_att,
    pos_length_att,
    keyword_att,
    payload_att,
    flags_att,
    boost_att,
  ) = {
    let attr = ts.get_attribute_source();
    let attribute_names = attr.get_attribute_name()?;

    if !output.is_empty() {
      assert!(attribute_names.contains(char_term_attribute::NAME));
      // Nonempty streams must expose both term interfaces. The attribute source checks how the
      // two are bound.
      assert!(attribute_names.contains(term_to_bytes_ref_attribute::NAME));
      attr.assert_term_attribute_identity();
    }

    let mut offset_att = false;
    if start_offsets.is_some() || end_offsets.is_some() || final_offset.is_some() {
      assert!(attribute_names.contains(offset_attribute::NAME));
      offset_att = true;
    }

    let mut type_att = false;
    if types.is_some() {
      assert!(attribute_names.contains(type_attribute::NAME));
      type_att = true;
    }

    let mut pos_incr_att = false;
    if pos_increments.is_some() || final_pos_inc.is_some() {
      assert!(attribute_names.contains(position_increment_attribute::NAME));
      pos_incr_att = true;
    }

    let mut pos_length_att = false;
    if pos_lengths.is_some() {
      assert!(attribute_names.contains(position_length_attribute::NAME));
      pos_length_att = true;
    }

    let mut keyword_att = false;
    if keyword_atts.is_some() {
      assert!(attribute_names.contains(keyword_attribute::NAME));
      keyword_att = true;
    }

    let mut payload_att = false;
    if payloads.is_some() {
      assert!(attribute_names.contains(payload_attribute::NAME));
      payload_att = true;
    }

    let mut flags_att = false;
    if flags.is_some() {
      assert!(attribute_names.contains(flags_attribute::NAME));
      flags_att = true;
    }

    let mut boost_att = false;
    if boost.is_some() {
      assert!(attribute_names.contains(boost_attribute::NAME));
      boost_att = true;
    }

    (
      offset_att,
      type_att,
      pos_incr_att,
      pos_length_att,
      keyword_att,
      payload_att,
      flags_att,
      boost_att,
    )
  };

  ts.get_attribute_source_mut().ensure_check_clear_attribute();

  // Map each graph position to the corresponding start or end offset.
  let mut pos_to_start_offset: HashMap<i32, i32> = HashMap::new();
  let mut pos_to_end_offset: HashMap<i32, i32> = HashMap::new();

  // TODO: Detect unintended duplicate tokens while allowing legitimate
  // duplicates such as those in LUCENE-7622.
  ts.reset()?;
  let mut pos = -1;
  let mut last_start_offset = 0;

  for i in 0..output.len() {
    // Clear the state and install bogus values to ensure the stream cannot
    // rely on attributes preserved from the previous token.
    ts.get_attribute_source_mut().clear_attributes()?;
    {
      let attr = ts.get_attribute_source_mut();
      attr.set_empty()?.append_str(Some("bogusTerm"))?;

      if offset_att {
        attr.set_offset(14584724, 24683243)?;
      }
      if type_att {
        attr.set_type("bogusType")?;
      }
      if pos_incr_att {
        attr.set_position_increment(45987657)?;
      }
      if pos_length_att {
        attr.set_position_length(45987653)?;
      }
      if keyword_att {
        attr.set_keyword((i & 1) == 0)?;
      }
      if payload_att {
        attr.set_payload(Some(BytesRef::from_bytes(vec![
          0x00,
          (-0x21i8) as u8,
          0x12,
          (-0x43i8) as u8,
          0x24,
        ])))?;
      }
      if flags_att {
        // Set every bit.
        attr.set_flags(!0)?;
      }
      if boost_att {
        attr.set_boost(-1.0)?;
      }
    }
    {
      let attr = ts.get_attribute_source_mut();
      // Reset the flag because this test called clear_attributes above.
      attr.get_and_reset_clear_called()?;
    }
    assert!(ts.increment_token()?, "token {} does not exist", i);
    let attr = ts.get_attribute_source_mut();
    assert!(
      attr.get_and_reset_clear_called()?,
      "clearAttributes() was not called correctly in TokenStream chain at token {}",
      i
    );

    assert_eq!(output[i], attr.to_string(), "term {}", i);

    if let Some(start_offsets) = start_offsets {
      assert_eq!(start_offsets[i], attr.start_offset()?);
    }

    if let Some(end_offsets) = end_offsets {
      assert_eq!(end_offsets[i], attr.end_offset()?);
    }
    if let Some(types) = types {
      assert_eq!(types[i], attr.type_()?);
    }
    if let Some(pos_increments) = pos_increments {
      assert_eq!(pos_increments[i], attr.get_position_increment()?);
    }
    if let Some(pos_lengths) = pos_lengths {
      assert_eq!(pos_lengths[i], attr.get_position_length()?);
    }
    if let Some(keyword_atts) = keyword_atts {
      assert_eq!(keyword_atts[i], attr.is_keyword()?);
    }
    if let Some(flags) = flags {
      assert_eq!(flags[i], attr.get_flags()?);
    }
    if let Some(boost) = boost {
      assert!((boost[i] - attr.get_boost()?).abs() <= 0.001);
    }
    if let Some(payloads) = payloads
      && let Some(payload) = &payloads[i]
    {
      let actual = attr.get_payload()?.unwrap();
      assert_eq!(
        payload.as_slice(),
        &actual.bytes[actual.offset..actual.offset + actual.length]
      );
    }
    // Check basic attribute invariants even when the caller did not assert them explicitly.
    if pos_incr_att {
      if i == 0 {
        assert!(attr.get_position_increment()? >= 1);
      } else {
        assert!(attr.get_position_increment()? >= 0);
      }
    }
    if pos_length_att {
      assert!(attr.get_position_length()? >= 1);
    }

    if offset_att {
      let start_offset = attr.start_offset()?;
      let end_offset = attr.end_offset()?;

      if let Some(final_offset) = final_offset {
        assert!(start_offset <= final_offset);
        assert!(end_offset <= final_offset);
      }

      assert!(attr.start_offset()? >= last_start_offset);
      last_start_offset = attr.start_offset()?;

      // Validate graph offsets. Tokens leaving the same position agree on
      // their start offset, and tokens arriving together agree on their end offset.
      if graph_offsets_are_correct && pos_length_att && pos_incr_att {
        let pos_inc = attr.get_position_increment()?;
        pos += pos_inc;

        let pos_length = attr.get_position_length()?;

        if let Some(expected_start_offset) = pos_to_start_offset.get(&pos) {
          // Another token leaves this position. Verify its start offset.
          assert_eq!(*expected_start_offset, start_offset);
        } else {
          // Record the first token leaving this position.
          pos_to_start_offset.insert(pos, start_offset);
        }

        let end_pos = pos + pos_length;

        if let Some(expected_end_offset) = pos_to_end_offset.get(&end_pos) {
          // Another token arrives at this position. Verify its end offset.
          assert_eq!(*expected_end_offset, end_offset);
        } else {
          // Record the first token arriving at this position.
          pos_to_end_offset.insert(end_pos, end_offset);
        }
      }
    }
  }

  if ts.increment_token()? {
    unreachable!("")
  }

  // Repeat the checks for stale state before end().
  {
    let attr = ts.get_attribute_source_mut();
    attr.clear_attributes()?;
    if !output.is_empty() {
      attr.set_empty()?.append_str(Some("bogusTerm"))?;
    }
    if offset_att {
      attr.set_offset(14584724, 24683243)?;
    }
    if type_att {
      attr.set_type("bogusType")?;
    }
    if pos_incr_att {
      attr.set_position_increment(45987657)?;
    }
    if pos_length_att {
      attr.set_position_length(45987653)?;
    }
    if keyword_att {
      attr.set_keyword(true)?;
    }
    if payload_att {
      attr.set_payload(Some(BytesRef::from_bytes(vec![
        0x00,
        (-0x21i8) as u8,
        0x12,
        (-0x43i8) as u8,
        0x24,
      ])))?;
    }
    if flags_att {
      // Set every bit.
      attr.set_flags(!0)?;
    }
    if boost_att {
      attr.set_boost(-1.0)?;
    }
    // Reset the flag after the test's own clear_attributes call.
    attr.get_and_reset_clear_called()?;
  }

  ts.end()?;
  assert!(ts.get_attribute_source_mut().get_and_reset_clear_called()?);
  let attr = ts.get_attribute_source();
  if let Some(final_offset) = final_offset {
    assert_eq!(final_offset, attr.end_offset()?);
  }
  if offset_att {
    assert!(attr.end_offset()? >= 0);
  }
  if let Some(final_pos_inc) = final_pos_inc {
    assert_eq!(final_pos_inc, attr.get_position_increment()?);
  }

  ts.close()?;
  Ok(())
}

#[allow(unused)]
#[allow(clippy::too_many_arguments)]
pub fn assert_token_stream_contents1<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
  final_pos_inc: Option<i32>,
  keyword_atts: Option<&[bool]>,
  graph_offsets_are_correct: bool,
  payloads: Option<&[Option<Vec<u8>>]>,
  flags: Option<&[i32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    final_offset,
    final_pos_inc,
    keyword_atts,
    graph_offsets_are_correct,
    payloads,
    flags,
    None,
  )
}

#[allow(unused)]
#[allow(clippy::too_many_arguments)]
pub fn assert_token_stream_contents2<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
  keyword_atts: Option<&[bool]>,
  graph_offsets_are_correct: bool,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents3(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    final_offset,
    keyword_atts,
    graph_offsets_are_correct,
    None,
  )
}

#[allow(clippy::too_many_arguments)]
pub fn assert_token_stream_contents3<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
  keyword_atts: Option<&[bool]>,
  graph_offsets_are_correct: bool,
  boost: Option<&[f32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    final_offset,
    None,
    keyword_atts,
    graph_offsets_are_correct,
    None,
    None,
    boost,
  )
}

#[allow(clippy::too_many_arguments)]
pub fn assert_token_stream_contents4<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
  final_pos_inc: Option<i32>,
  keyword_atts: Option<&[bool]>,
  graph_offsets_are_correct: bool,
  payloads: Option<&[Option<Vec<u8>>]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    final_offset,
    final_pos_inc,
    keyword_atts,
    graph_offsets_are_correct,
    payloads,
    None,
    None,
  )
}

#[allow(clippy::too_many_arguments)]
pub fn assert_token_stream_contents5<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
  graph_offsets_are_correct: bool,
  boost: Option<&[f32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents3(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    final_offset,
    None,
    graph_offsets_are_correct,
    boost,
  )
}

#[allow(clippy::too_many_arguments)]
pub fn assert_token_stream_contents6<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
  graph_offsets_are_correct: bool,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents3(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    final_offset,
    None,
    graph_offsets_are_correct,
    None,
  )
}

#[allow(clippy::too_many_arguments)]
pub fn assert_token_stream_contents7<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents6(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    final_offset,
    true,
  )
}

#[allow(clippy::too_many_arguments)]
pub fn assert_token_stream_contents8<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
  boost: Option<&[f32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents5(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    final_offset,
    true,
    boost,
  )
}

#[allow(unused)]
pub fn assert_token_stream_contents9<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  final_offset: Option<i32>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    None,
    final_offset,
  )
}

#[allow(unused)]
pub fn assert_token_stream_contents10<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    None,
    None,
  )
}

#[allow(unused)]
pub fn assert_token_stream_contents11<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(
    ts,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    None,
  )
}

#[allow(non_snake_case)]
pub fn assert_token_stream_contents12<TS>(ts: &mut TS, output: &[&str]) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(ts, output, None, None, None, None, None, None)
}

#[allow(unused)]
pub fn assert_token_stream_contents13<TS>(
  ts: &mut TS,
  output: &[&str],
  types: Option<&[&str]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(ts, output, None, None, types, None, None, None)
}

#[allow(unused)]
pub fn assert_token_stream_contents14<TS>(
  ts: &mut TS,
  output: &[&str],
  pos_increments: Option<&[i32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(ts, output, None, None, None, pos_increments, None, None)
}

#[allow(unused)]
pub fn assert_token_stream_contents15<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(
    ts,
    output,
    start_offsets,
    end_offsets,
    None,
    None,
    None,
    None,
  )
}

#[allow(unused)]
pub fn assert_token_stream_contents16<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  final_offset: Option<i32>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(
    ts,
    output,
    start_offsets,
    end_offsets,
    None,
    None,
    None,
    final_offset,
  )
}

#[allow(unused)]
pub fn assert_token_stream_contents17<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  pos_increments: Option<&[i32]>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(
    ts,
    output,
    start_offsets,
    end_offsets,
    None,
    pos_increments,
    None,
    None,
  )
}

#[allow(non_snake_case)]
pub fn assert_token_stream_contents18<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  pos_increments: Option<&[i32]>,
  final_offset: Option<i32>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(
    ts,
    output,
    start_offsets,
    end_offsets,
    None,
    pos_increments,
    None,
    final_offset,
  )
}

#[allow(unused)]
pub fn assert_token_stream_contents19<TS>(
  ts: &mut TS,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  final_offset: Option<i32>,
) -> Result<()>
where
  TS: TokenStream,
  TS::Attrs: TestTokenStreamAttributes,
{
  assert_token_stream_contents7(
    ts,
    output,
    start_offsets,
    end_offsets,
    None,
    pos_increments,
    pos_lengths,
    final_offset,
  )
}

fn with_analyzer_token_stream<A, F>(a: &A, input: &str, f: F) -> Result<()>
where
  A: Analyzer,
  F: FnOnce(&mut AnalyzerTokenStreams) -> Result<()>,
{
  let field = "dummy";
  let mut ts = a.token_stream(field, ReaderEnum::from(input))?;
  f(&mut ts)
}

#[allow(unused)]
#[allow(clippy::too_many_arguments)]
pub fn assert_analyzes_to1<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  with_analyzer_token_stream(a, input, |ts| {
    assert_token_stream_contents10(
      ts,
      output,
      start_offsets,
      end_offsets,
      types,
      pos_increments,
    )
  })?;
  check_reset_exception(a, input)?;
  check_analysis_consistency1(random, a, true, input)
}

#[allow(clippy::too_many_arguments)]
pub fn assert_analyzes_to2<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to3(
    random,
    a,
    input,
    output,
    start_offsets,
    end_offsets,
    types,
    pos_increments,
    pos_lengths,
    None,
  )
}

#[allow(clippy::too_many_arguments)]
pub fn assert_analyzes_to3<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  boost: Option<&[f32]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  with_analyzer_token_stream(a, input, |ts| {
    let len = input.encode_utf16().count();
    assert_token_stream_contents8(
      ts,
      output,
      start_offsets,
      end_offsets,
      types,
      pos_increments,
      pos_lengths,
      Some(len as i32),
      boost,
    )
  })?;
  check_reset_exception(a, input)?;
  check_analysis_consistency1(random, a, true, input)
}

#[allow(unused)]
#[allow(clippy::too_many_arguments)]
pub fn assert_analyzes_to4<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  graph_offsets_are_correct: bool,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  with_analyzer_token_stream(a, input, |ts| {
    let len = input.encode_utf16().count();
    assert_token_stream_contents6(
      ts,
      output,
      start_offsets,
      end_offsets,
      types,
      pos_increments,
      pos_lengths,
      Some(len as i32),
      graph_offsets_are_correct,
    )
  })?;
  check_reset_exception(a, input)?;
  check_analysis_consistency2(random, a, true, input, graph_offsets_are_correct)
}

#[allow(unused)]
#[allow(clippy::too_many_arguments)]
pub fn assert_analyzes_to5<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
  graph_offsets_are_correct: bool,
  payloads: Option<&[Option<Vec<u8>>]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  with_analyzer_token_stream(a, input, |ts| {
    let len = input.encode_utf16().count();
    assert_token_stream_contents4(
      ts,
      output,
      start_offsets,
      end_offsets,
      types,
      pos_increments,
      pos_lengths,
      Some(len as i32),
      None,
      None,
      graph_offsets_are_correct,
      payloads,
    )
  })?;
  check_reset_exception(a, input)?;
  check_analysis_consistency2(random, a, true, input, graph_offsets_are_correct)
}

pub fn assert_analyzes_to6<A, R>(random: &mut R, a: &A, input: &str, output: &[&str]) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to2(random, a, input, output, None, None, None, None, None)
}

pub fn assert_analyzes_to7<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  types: Option<&[&str]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to2(random, a, input, output, None, None, types, None, None)
}

pub fn assert_analyzes_to8<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  pos_increments: Option<&[i32]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to2(
    random,
    a,
    input,
    output,
    None,
    None,
    None,
    pos_increments,
    None,
  )
}

#[allow(unused)]
pub fn assert_analyzes_to_positions1<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to2(
    random,
    a,
    input,
    output,
    None,
    None,
    None,
    pos_increments,
    pos_lengths,
  )
}

#[allow(unused)]
pub fn assert_analyzes_to_positions2<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  types: Option<&[&str]>,
  pos_increments: Option<&[i32]>,
  pos_lengths: Option<&[i32]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to2(
    random,
    a,
    input,
    output,
    None,
    None,
    types,
    pos_increments,
    pos_lengths,
  )
}

pub fn assert_analyzes_to9<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to2(
    random,
    a,
    input,
    output,
    start_offsets,
    end_offsets,
    None,
    None,
    None,
  )
}

#[allow(unused)]
pub fn assert_analyzes_to10<A, R>(
  random: &mut R,
  a: &A,
  input: &str,
  output: &[&str],
  start_offsets: Option<&[i32]>,
  end_offsets: Option<&[i32]>,
  pos_increments: Option<&[i32]>,
) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to2(
    random,
    a,
    input,
    output,
    start_offsets,
    end_offsets,
    None,
    pos_increments,
    None,
  )
}

fn check_reset_exception<A>(a: &A, input: &str) -> Result<()>
where
  A: Analyzer,
{
  let field = "bogus";
  {
    let mut ts = a.token_stream(field, ReaderEnum::from(input))?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ts.increment_token()));
    let finally_result =
      std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
        // After deliberately skipping reset, consume the stream correctly.
        ts.reset()?;
        while ts.increment_token()? {}
        ts.end()?;
        ts.close()
      }));
    let result = IOUtils::finally_caught_result(result, finally_result);
    match result {
      // The usual result is an illegal-state error. An immediate end of stream
      // is also tolerated, but returning a token before reset is a failure.
      Err(error) if error.is_illegal_state_error() => {},
      Err(error) => unreachable!("got wrong error when reset() not called: {error}"),
      Ok(true) => {
        // The cleanup pass has already reset, consumed and closed the stream,
        // so its attributes no longer describe the unexpected token.
        unreachable!("didn't get expected error when reset() not called")
      },
      Ok(false) => {},
    }
  }
  // Finish a stream without closing it, then try to reuse its components.
  // Close the cached stream during cleanup even if the reuse attempt fails.
  {
    let mut ts = a.token_stream(field, ReaderEnum::from(input))?;
    ts.reset()?;
    while ts.increment_token()? {}
    ts.end()?;
  }
  let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
    let _ts = a.token_stream(field, ReaderEnum::from(input))?;
    unreachable!("didn't get expected error when close() not called")
  }));
  let finally_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<()> {
    a.get_reuse_strategy()
      .get_reusable_components(field)?
      .ok_or_else(|| LuceneError::illegal_state("reusable components are missing"))?
      .get_token_stream()?
      .close()
  }));
  let result = IOUtils::finally_caught_result(result, finally_result);
  match result {
    // Reusing a stream without closing it must fail with an illegal state.
    Err(error) if error.is_illegal_state_error() => {},
    Err(error) => unreachable!("didn't get expected error: {error}"),
    Ok(()) => unreachable!("didn't get expected error when close() not called"),
  }
  Ok(())
}
/// Checks that the input produces one expected term, useful for testing stemmers.
pub fn check_one_term<A, R>(random: &mut R, a: &A, input: &str, expect: &str) -> Result<()>
where
  A: Analyzer,
  R: Rng + ?Sized,
{
  assert_analyzes_to6(random, a, input, &[expect])?;
  Ok(())
}

/// Exercises an analyzer repeatedly with randomized input.
pub(crate) fn check_random_data<R: Rng + ?Sized, A: Analyzer + 'static>(
  random: &mut R,
  a: &Arc<A>,
  iterations: i32,
  max_word_length: usize,
) -> Result<()> {
  check_random_data_with_options(random, a, iterations, max_word_length, false, true)
}

/// Exercises an analyzer with randomized input. Prefer varied Unicode input. Set `simple` to
/// restrict the test to ASCII. Enable `graph_offsets_are_correct` to require common start and end
/// offsets at shared graph positions.
pub(crate) fn check_random_data_with_options<R: Rng + ?Sized, A: Analyzer + 'static>(
  random: &mut R,
  a: &Arc<A>,
  iterations: i32,
  max_word_length: usize,
  simple: bool,
  graph_offsets_are_correct: bool,
) -> Result<()> {
  check_reset_exception(a.as_ref(), "best effort")?;
  let seed = random.random();
  let use_char_filter = random.random();
  let codec_ok = iterations as usize * max_word_length < 100_000;
  let dir = if rarely(random) && codec_ok {
    Some(new_fs_directory(
      random,
      create_temp_dir_with_prefix("bttc")?,
    )?)
  } else {
    None
  };

  let mut writer_random = random_from_seed(seed);
  let iw = dir
    .as_ref()
    .map(|dir| {
      RandomIndexWriter::with_analyzer(
        &mut writer_random,
        Arc::clone(dir),
        AnalyzerEnum::Custom(Box::new(Arc::clone(a))),
      )
    })
    .transpose()?;

  let result = catch_unwind(AssertUnwindSafe(move || {
    check_random_data_with_writer(
      seed,
      a.as_ref(),
      iterations,
      max_word_length,
      use_char_filter,
      simple,
      graph_offsets_are_correct,
      iw.as_ref(),
    )?;

    // Each worker replays exactly the same inputs and reader behavior.
    // The single-threaded pass exercised the same input and reuse sequence.
    // A failure limited to concurrent replay suggests a thread-safety problem.
    let num_threads = TestUtil::next_int(random, 2, 4) as usize;
    let starting_gun = Barrier::new(num_threads + 1);
    thread::scope(|scope| -> Result<()> {
      let workers: Vec<_> = (0..num_threads)
        .map(|_| {
          scope.spawn(|| {
            starting_gun.wait();
            // Replay the same text and verify reproducibility across repeated uses.
            check_random_data_with_writer(
              seed,
              a.as_ref(),
              iterations,
              max_word_length,
              use_char_filter,
              simple,
              graph_offsets_are_correct,
              iw.as_ref(),
            )
          })
        })
        .collect();
      starting_gun.wait();
      // Collect worker failures at join to avoid introducing extra memory
      // barriers inside the loop under test.
      let results: Vec<_> = workers.into_iter().map(|worker| worker.join()).collect();
      for result in results {
        match result {
          Ok(result) => result?,
          Err(payload) => resume_unwind(payload),
        }
      }
      Ok(())
    })?;

    if let Some(iw) = iw {
      iw.close(&mut writer_random)?;
    }
    Ok(())
  }));
  // Close the test directory even on failure, preserving the original error
  // if close-time index checking also fails.
  let close_result = catch_unwind(AssertUnwindSafe(|| {
    dir.as_ref().map_or(Ok(()), CloseableRef::close)
  }));
  IOUtils::use_or_suppress_caught_result(result, close_result)
}

#[allow(clippy::too_many_arguments)]
fn check_random_data_with_writer<A: Analyzer>(
  seed: u64,
  a: &A,
  iterations: i32,
  max_word_length: usize,
  use_char_filter: bool,
  simple: bool,
  graph_offsets_are_correct: bool,
  iw: Option<&RandomIndexWriter<DirEnum>>,
) -> Result<()> {
  let mut random = random_from_seed(seed);
  let mut writer_random = random_from_seed(seed);
  let bogus = StringReader::new("");
  let new_field = |ft: &FieldType| Field::from_reader("dummy", bogus.clone(), ft.clone());
  let mut document = if iw.is_some() {
    let mut doc = Document::new();
    let mut ft = FieldType::from_ref(&*TYPE_NOT_STORED)?;
    if random.random() {
      ft.set_store_term_vectors(true)?;
      ft.set_store_term_vector_offsets(random.random())?;
      ft.set_store_term_vector_positions(random.random())?;
      if ft.store_term_vector_positions() {
        ft.set_store_term_vector_payloads(random.random())?;
      }
    }
    if random.random() {
      ft.set_omit_norms(true)?;
    }
    ft.set_index_options(match random.random_range(0..4) {
      0 => IndexOptions::Docs,
      1 => IndexOptions::DocsAndFreqs,
      2 => IndexOptions::DocsAndFreqsAndPositions,
      _ => IndexOptions::DocsAndFreqsAndPositionsAndOffsets,
    })?;
    doc.add(new_field(&ft)?);
    Some((doc, ft))
  } else {
    None
  };

  for _ in 0..iterations {
    let text = TestUtil::random_analysis_string(&mut random, max_word_length, simple);
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
      let current_field = document.as_mut().map(|(doc, _)| {
        let Some(Fields::Field(field)) = doc.into_iter().next_back() else {
          unreachable!("the randomized document contains only reader-backed fields");
        };
        field
      });
      check_analysis_consistency(
        &mut random,
        a,
        use_char_filter,
        &text,
        graph_offsets_are_correct,
        current_field,
      )?;
      if let (Some(iw), Some((doc, ft))) = (iw, &mut document) {
        if random.random_range(0..7) == 0 {
          // Pile up a multivalued field.
          doc.add(new_field(ft)?);
        } else {
          iw.add_document(&mut writer_random, &mut *doc)?;
          // Back to one field.
          doc.remove_fields("dummy");
          doc.add(new_field(ft)?);
        }
      }
      Ok(())
    }));
    if !matches!(result, Ok(Ok(()))) {
      // TODO: Pass a separate seed to check_analysis_consistency and log it here.
      // Rust debug formatting escapes line breaks and carriage returns in the
      // failed text while keeping ordinary ASCII readable.
      eprintln!("TEST FAIL: use_char_filter={use_char_filter} text={text:?}");
    }
    match result {
      Ok(result) => result?,
      Err(payload) => resume_unwind(payload),
    }
  }
  Ok(())
}

pub fn check_analysis_consistency1<R, A>(
  random: &mut R,
  a: &A,
  use_char_filter: bool,
  text: &str,
) -> Result<()>
where
  R: Rng + ?Sized,
  A: Analyzer,
{
  check_analysis_consistency2(random, a, use_char_filter, text, true)
}

pub fn check_analysis_consistency2<R, A>(
  random: &mut R,
  a: &A,
  use_char_filter: bool,
  text: &str,
  graph_offsets_are_correct: bool,
) -> Result<()>
where
  R: Rng + ?Sized,
  A: Analyzer,
{
  check_analysis_consistenc3(
    random,
    a,
    use_char_filter,
    text,
    graph_offsets_are_correct,
    None,
  )
}
pub fn check_analysis_consistenc3<R, A>(
  random: &mut R,
  a: &A,
  use_char_filter: bool,
  text: &str,
  graph_offsets_are_correct: bool,
  field: Option<&mut Field>,
) -> Result<()>
where
  R: Rng + ?Sized,
  A: Analyzer,
{
  check_analysis_consistency(
    random,
    a,
    use_char_filter,
    text,
    graph_offsets_are_correct,
    field,
  )
}

// Analyze the same text repeatedly with the same optional character filter. Compare the results
// across reuse and prepare the reader-backed field when indexing is requested.
fn check_analysis_consistency<R: Rng + ?Sized, A: Analyzer>(
  random: &mut R,
  a: &A,
  use_char_filter: bool,
  text: &str,
  graph_offsets_are_correct: bool,
  field: Option<&mut Field>,
) -> Result<()> {
  let remainder = random.random_range(0..10);
  let maybe_filter = |reader| -> Result<ReaderEnum> {
    if use_char_filter {
      Ok(ReaderEnum::MockCharFilter(MockCharFilter::new(
        reader, remainder,
      )?))
    } else {
      Ok(reader)
    }
  };
  let (has_offset, has_position_increment, has_position_length, has_type);
  let (mut tokens, mut types, mut positions, mut position_lengths, mut starts, mut ends);
  {
    let mut stream = a.token_stream("dummy", maybe_filter(StringReader::new(text).into())?)?;
    let attrs = stream.get_attribute_source();
    let has_term = attrs.has_attribute(AttributeKey::CharTerm);
    has_offset = attrs.has_attribute(AttributeKey::Offset);
    has_position_increment = attrs.has_attribute(AttributeKey::PositionIncrement);
    has_position_length = attrs.has_attribute(AttributeKey::PositionLength);
    has_type = attrs.has_attribute(AttributeKey::Type);
    tokens = Vec::new();
    types = Vec::new();
    positions = Vec::new();
    position_lengths = Vec::new();
    starts = Vec::new();
    ends = Vec::new();
    stream.reset()?;

    // Record the terms and available attributes as the reference for replay.
    while stream.increment_token()? {
      let attrs = stream.get_attribute_source();
      assert!(has_term, "has no CharTermAttribute");
      tokens.push(attrs.to_string());
      if has_type {
        types.push(attrs.type_()?.to_owned());
      }
      if has_position_increment {
        positions.push(attrs.get_position_increment()?);
      }
      if has_position_length {
        position_lengths.push(attrs.get_position_length()?);
      }
      if has_offset {
        starts.push(attrs.start_offset()?);
        ends.push(attrs.end_offset()?);
      }
    }
    stream.end()?;
    stream.close()?;
  }

  // Only interrupt a pass when both the input and the token list are nonempty.
  // A keyword tokenizer can produce a token even for empty input. Always run
  // the clean replay below to check reuse and the usual stream invariants.
  if !tokens.is_empty() && !text.is_empty() {
    // Optionally interrupt a second pass before the clean replay.
    let evilness = random.random_range(0..50);
    if evilness == 17 {
      // Count Unicode scalars in the original reader, before the optional
      // character filter. The first read or the read at EOF can fail too.
      let mut reader = MockReaderWrapper::new(random.random(), StringReader::new(text));
      reader.throw_exc_after_char(random.random_range(0..=text.chars().count()));
      // Some tokenizers read when set_reader is called, so token_stream can fail too.
      // A pattern-based tokenizer might read during initialization.
      // Allow that behavior even though tokenizers usually read on increment_token.
      match a.token_stream(
        "dummy",
        maybe_filter(ReaderEnum::MockReaderWrapper(reader))?,
      ) {
        Ok(mut stream) => {
          let failure = (|| -> Result<()> {
            stream.reset()?;
            while stream.increment_token()? {}
            Ok(())
          })()
          .expect_err("did not hit the injected reader failure");
          assert!(
            MockReaderWrapper::is_my_evil_exception(&failure),
            "{failure}"
          );
          // Ignore MockTokenizer's wrong-state error after an interrupted read.
          if let Err(error) = stream.end()
            && (!error.is_illegal_state_error()
              || !error.to_string().contains("end() called in wrong state="))
          {
            return Err(error);
          }
          // Only the expected wrong-state error is acceptable after interruption.
          stream.close()?;
        },
        Err(error) => assert!(MockReaderWrapper::is_my_evil_exception(&error), "{error}"),
      }
    } else if evilness == 7 {
      // Only consume a subset of the tokens.
      let num_tokens_to_read = random.random_range(0..tokens.len());
      let mut stream = a.token_stream("dummy", maybe_filter(StringReader::new(text).into())?)?;
      stream.reset()?;
      for _ in 0..num_tokens_to_read {
        assert!(stream.increment_token()?);
      }
      // Ignore MockTokenizer's wrong-state error after a partial read.
      if let Err(error) = stream.end()
        && (!error.is_illegal_state_error()
          || !error.to_string().contains("end() called in wrong state="))
      {
        return Err(error);
      }
      // An early end is expected after partial consumption.
      stream.close()?;
    }
  }

  // Final pass: verify clean tokenization matches the first pass.
  let seed = random.random();
  let replay_reader = || {
    let mut random = random_from_seed(seed);
    let reader = StringReader::new(text);
    if random.random_range(0..30) == 7 {
      ReaderEnum::MockReaderWrapper(MockReaderWrapper::new(random.random(), reader))
    } else {
      reader.into()
    }
  };
  {
    let mut stream = a.token_stream("dummy", maybe_filter(replay_reader())?)?;
    // Always compare terms. If offsets are available, also compare the ranges
    // and the final UTF-16 offset. Only compare increments, position lengths
    // and types against the first pass when both offsets and increments are
    // available. The helper still checks basic invariants on other attributes.
    let check_positions = has_offset && has_position_increment;
    let types: Vec<_> = types.iter().map(String::as_str).collect();
    assert_token_stream_contents6(
      &mut *stream,
      &tokens.iter().map(String::as_str).collect::<Vec<_>>(),
      has_offset.then_some(starts.as_slice()),
      has_offset.then_some(ends.as_slice()),
      (check_positions && has_type).then_some(types.as_slice()),
      check_positions.then_some(positions.as_slice()),
      (check_positions && has_position_length).then_some(position_lengths.as_slice()),
      has_offset.then_some(text.encode_utf16().count() as i32),
      graph_offsets_are_correct,
    )?;
  }
  // TODO: Check more than successful completion of normalization.
  a.normalize("dummy", text)?;

  if let Some(field) = field {
    field.set_reader_value(maybe_filter(replay_reader())?)?;
  }
  Ok(())
}

/// Checks analysis consistency, then compares all accepted token paths with `expected`. Closes
/// the analyzer stream even if graph conversion fails.
pub fn assert_graph_strings<A: Analyzer>(
  analyzer: &A,
  text: &str,
  expected: &[&str],
) -> Result<()> {
  check_analysis_consistency2(
    &mut crate::test_framework::core::util::lucene_test_case::random(),
    analyzer,
    true,
    text,
    true,
  )?;
  let mut stream = analyzer.token_stream("dummy", text.into())?;
  let result = assert_graph_strings_stream(&mut *stream, expected);
  IOUtils::use_or_suppress_result(result, stream.close())
}

/// Compares the complete set of paths from a stream whose reader is already installed. Repeated
/// spellings and enumeration order do not affect the comparison.
pub fn assert_graph_strings_stream<T: TokenStream>(
  stream: &mut T,
  expected: &[&str],
) -> Result<()> {
  let actual = get_graph_strings_stream(stream)?;
  let expected_set: HashSet<_> = expected.iter().copied().collect();
  for path in &actual {
    assert!(
      expected_set.contains(path.as_str()),
      "Analyzer created unexpected string path: {path}\nexpected: {expected_set:?}\nactual: {actual:?}"
    );
  }
  for &path in expected {
    assert!(
      actual.contains(path),
      "Missing string path: {path}\nexpected: {expected_set:?}\nactual: {actual:?}"
    );
  }
  Ok(())
}

/// Collects distinct paths from the analyzer and closes the stream after enumeration.
pub fn get_graph_strings<A: Analyzer>(analyzer: &A, text: &str) -> Result<HashSet<String>> {
  let mut stream = analyzer.token_stream("dummy", text.into())?;
  let result = get_graph_strings_stream(&mut *stream);
  IOUtils::use_or_suppress_result(result, stream.close())
}

/// Converts the stream to a byte automaton and enumerates its finite paths without a count limit.
/// Each position separator becomes a space in the returned UTF-8 strings.
pub fn get_graph_strings_stream<T: TokenStream>(stream: &mut T) -> Result<HashSet<String>> {
  let automaton = TokenStreamToAutomaton::new().to_automaton(stream)?;
  let paths = AutomatonTestUtil::get_finite_strings_recursive(&automaton, -1)?;
  let mut scratch = BytesRefBuilder::<Vec<u8>>::new();
  let mut strings = HashSet::with_capacity(paths.len());
  for path in paths {
    let bytes = Util::to_bytes_ref(&path, &mut scratch)?;
    strings.insert(bytes.utf8_to_string()?.replace(POS_SEP as u8 as char, " "));
  }
  Ok(strings)
}
