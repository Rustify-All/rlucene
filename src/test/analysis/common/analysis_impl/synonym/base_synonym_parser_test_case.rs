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
use crate::analysis::common::analysis_impl::synonym::synonym_map::{SynonymMap, WORD_SEPARATOR};
use crate::core::analysis::analyzer::Analyzer;
use crate::core::store::{byte_array_data_input::ByteArrayDataInput, data_input::DataInput};
use crate::core::util::error::lucene_error::Result;
use crate::core::util::fst_impl::util::Util;
use crate::core::util::ints_ref_builder::IntsRefBuilder;
use crate::test_framework::core::analysis::base_token_stream_test_case::assert_analyzes_to2;
use crate::test_framework::core::util::lucene_test_case::random;
use std::collections::HashSet;

#[allow(dead_code)] // for quick search
struct BaseSynonymParserTestCase;

pub(super) fn assert_entry_equals(
  map: &SynonymMap,
  word: &str,
  include_orig: bool,
  synonyms: &[&str],
) -> Result<()> {
  let word = word.replace(' ', "\0");
  let mut scratch = IntsRefBuilder::<Vec<i32>>::new();
  Util::to_utf32(&word, &mut scratch)?;
  let value =
    Util::get_from_ints(map.fst.as_deref().expect("nonempty map"), scratch.get())?.flatten();
  let bytes = value.unwrap_or_else(|| panic!("No synonyms found for: {word}"));
  let mut bytes_reader =
    ByteArrayDataInput::with_range(bytes.bytes.as_slice(), bytes.offset, bytes.length);
  let code = bytes_reader.read_vint()? as u32;
  let keep_orig = code & 1 == 0;
  assert_eq!(
    include_orig, keep_orig,
    "Include original different than expected"
  );
  let count = code >> 1;
  assert_eq!(synonyms.len(), count as usize, "Invalid synonym count");
  let synonym_set: HashSet<_> = synonyms.iter().copied().collect();
  for _ in 0..count {
    let synonym = map
      .word(bytes_reader.read_vint()?)?
      .replace(WORD_SEPARATOR, " ");
    assert!(
      synonym_set.contains(synonym.as_str()),
      "Unexpected synonym found: {synonym}"
    );
  }
  Ok(())
}
pub(super) fn assert_entry_absent(map: &SynonymMap, word: &str) -> Result<()> {
  let word = word.replace(' ', "\0");
  let mut scratch = IntsRefBuilder::<Vec<i32>>::new();
  Util::to_utf32(&word, &mut scratch)?;
  let value =
    Util::get_from_ints(map.fst.as_deref().expect("nonempty map"), scratch.get())?.flatten();
  assert!(value.is_none(), "There should be no synonyms for: {word}");
  Ok(())
}
pub(super) fn assert_entry_equals_single(
  map: &SynonymMap,
  word: &str,
  include_orig: bool,
  synonym: &str,
) -> Result<()> {
  assert_entry_equals(map, word, include_orig, &[synonym])
}
pub(super) fn assert_analyzes_to_positions<A: Analyzer>(
  a: &A,
  input: &str,
  output: &[&str],
  types: &[&str],
  pos_increments: &[i32],
  pos_lengths: &[i32],
) -> Result<()> {
  assert_analyzes_to2(
    &mut random(),
    a,
    input,
    output,
    None,
    None,
    Some(types),
    Some(pos_increments),
    Some(pos_lengths),
  )
}
