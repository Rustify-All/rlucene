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
use crate::analysis::common::analysis_impl::core::flatten_graph_filter::FlattenGraphFilter;
use crate::analysis::common::analysis_impl::core::whitespace_tokenizer::WhitespaceTokenizer;
use crate::analysis::common::analysis_impl::synonym::{
  synonym_graph_filter::SynonymGraphFilter,
  synonym_map::{Builder, SynonymMap},
};
use crate::core::analysis::analyzer::{Analyzer, AnalyzerStoredValue, TokenStreamComponents};
use crate::core::analysis::automaton_to_token_stream::AutomatonToTokenStream;
use crate::core::analysis::char_array_set::CharArraySet;
use crate::core::analysis::stop_filter::StopFilter;
use crate::core::analysis::token_stream::AnalyzerTokenStreams;
use crate::core::analysis::token_stream::TokenStream;
use crate::core::analysis::token_stream_to_automaton::{POS_SEP, TokenStreamToAutomaton};
use crate::core::index::BytesRef;
use crate::core::util::attribute_source::Attributes;
use crate::core::util::automation::automata::Automata;
use crate::core::util::automation::automaton::Automaton;
use crate::core::util::automation::operations::Operations;
use crate::core::util::automation::transition::Transition;
use crate::core::util::automation::transition_accessor::TransitionAccessor;
use crate::core::util::close::Closeable;
use crate::core::util::error::lucene_error::Result;
use crate::test_framework::core::analysis::base_token_stream_test_case::{
  assert_analyzes_to4, assert_token_stream_contents1,
};
use crate::test_framework::core::analysis::canned_token_stream::CannedTokenStream;
use crate::test_framework::core::analysis::mock_tokenizer::{MockTokenizer, SIMPLE};
use crate::test_framework::core::analysis::token::{Token, with_all};
use crate::test_framework::core::util::lucene_test_case::random;
use rand::{Rng, RngExt};
use std::sync::Arc;

#[allow(dead_code)] // for quick search
struct TestFlattenGraphFilter;

fn token(
  term: &str,
  pos_inc: i32,
  pos_length: i32,
  start_offset: i32,
  end_offset: i32,
) -> Result<Token> {
  with_all(term, pos_inc, start_offset, end_offset, pos_length)
}

#[test]
fn test_simple_mock() -> Result<()> {
  struct SimpleMock(AnalyzerStoredValue);
  impl Analyzer for SimpleMock {
    fn create_components(&self, _field: &str) -> Result<TokenStreamComponents> {
      let tokenizer = MockTokenizer::with_default_max_token_length(random(), SIMPLE.clone(), true);
      let ts: Box<dyn TokenStream<Attrs = Attributes> + Send + Sync> =
        Box::new(FlattenGraphFilter::new(tokenizer));
      Ok(TokenStreamComponents::new(ts, None))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.0
    }
  }
  impl Closeable for SimpleMock {
    fn close(&mut self) -> Result<()> {
      self.0.close()
    }
  }
  let a = SimpleMock(AnalyzerStoredValue::new());
  assert_analyzes_to4(
    &mut random(),
    &a,
    "wtf happened",
    &["wtf", "happened"],
    Some(&[0, 4]),
    Some(&[3, 12]),
    None,
    Some(&[1, 1]),
    Some(&[1, 1]),
    true,
  )
}

// Terms already stacked at the same output positions must keep their order, offsets and spans.
#[test]
fn test_already_flatten() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    12,
    0,
    vec![
      token("wtf", 1, 1, 0, 3)?,
      token("what", 0, 1, 0, 3)?,
      token("wow", 0, 1, 0, 3)?,
      token("the", 1, 1, 0, 3)?,
      token("that's", 0, 1, 0, 3)?,
      token("fudge", 1, 1, 0, 3)?,
      token("funny", 0, 1, 0, 3)?,
      token("happened", 1, 1, 4, 12)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &[
      "wtf", "what", "wow", "the", "that's", "fudge", "funny", "happened",
    ],
    Some(&[0, 0, 0, 0, 0, 0, 0, 4]),
    Some(&[3, 3, 3, 3, 3, 3, 3, 12]),
    None,
    Some(&[1, 0, 0, 1, 0, 1, 0, 1]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1]),
    Some(12),
    None,
    None,
    true,
    None,
    None,
  )
}

// Two three-word expansions run in parallel with "wtf". Flattening stacks corresponding words at
// three successive positions before "happened".
#[test]
fn test_wtf1() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    12,
    0,
    vec![
      token("wtf", 1, 5, 0, 3)?,
      token("what", 0, 1, 0, 3)?,
      token("wow", 0, 3, 0, 3)?,
      token("the", 1, 1, 0, 3)?,
      token("fudge", 1, 3, 0, 3)?,
      token("that's", 1, 1, 0, 3)?,
      token("funny", 1, 1, 0, 3)?,
      token("happened", 1, 1, 4, 12)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &[
      "wtf", "what", "wow", "the", "that's", "fudge", "funny", "happened",
    ],
    Some(&[0, 0, 0, 0, 0, 0, 0, 4]),
    Some(&[3, 3, 3, 3, 3, 3, 3, 12]),
    None,
    Some(&[1, 0, 0, 1, 0, 1, 0, 1]),
    Some(&[3, 1, 1, 1, 1, 1, 1, 1]),
    Some(12),
    None,
    None,
    true,
    None,
    None,
  )
}

// Move "wtf" behind both initial alternatives. Its position length must still span the three
// flattened positions.
#[test]
fn test_wtf2() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    12,
    0,
    vec![
      token("what", 1, 1, 0, 3)?,
      token("wow", 0, 3, 0, 3)?,
      token("wtf", 0, 5, 0, 3)?,
      token("the", 1, 1, 0, 3)?,
      token("fudge", 1, 3, 0, 3)?,
      token("that's", 1, 1, 0, 3)?,
      token("funny", 1, 1, 0, 3)?,
      token("happened", 1, 1, 4, 12)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &[
      "what", "wow", "wtf", "the", "that's", "fudge", "funny", "happened",
    ],
    Some(&[0, 0, 0, 0, 0, 0, 0, 4]),
    Some(&[3, 3, 3, 3, 3, 3, 3, 12]),
    None,
    Some(&[1, 0, 0, 1, 0, 1, 0, 1]),
    Some(&[1, 1, 3, 1, 1, 1, 1, 1]),
    Some(12),
    None,
    None,
    true,
    None,
    None,
  )
}

// Supply overlapping matches directly. A greedy synonym filter would consume "oz" with "wizard of
// oz" before it could start "oz screams".
#[test]
fn test_non_greedy_synonyms() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    20,
    0,
    vec![
      token("wizard", 1, 1, 0, 6)?,
      token("wizard_of_oz", 0, 3, 0, 12)?,
      token("of", 1, 1, 7, 9)?,
      token("oz", 1, 1, 10, 12)?,
      token("oz_screams", 0, 2, 10, 20)?,
      token("screams", 1, 1, 13, 20)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &[
      "wizard",
      "wizard_of_oz",
      "of",
      "oz",
      "oz_screams",
      "screams",
    ],
    Some(&[0, 0, 7, 10, 10, 13]),
    Some(&[6, 12, 9, 12, 20, 20]),
    None,
    Some(&[1, 0, 1, 1, 0, 1]),
    Some(&[1, 3, 1, 1, 2, 1]),
    Some(20),
    None,
    None,
    true,
    None,
    None,
  )
}

#[test]
fn test_non_graph() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    22,
    0,
    vec![
      token("hello", 1, 1, 0, 5)?,
      token("pseudo", 1, 1, 6, 12)?,
      token("world", 1, 1, 13, 18)?,
      token("fun", 1, 1, 19, 22)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["hello", "pseudo", "world", "fun"],
    Some(&[0, 6, 13, 19]),
    Some(&[5, 12, 18, 22]),
    None,
    Some(&[1, 1, 1, 1]),
    Some(&[1, 1, 1, 1]),
    Some(22),
    None,
    None,
    true,
    None,
    None,
  )
}

// The missing position before "hole" must survive flattening as an increment of two.
#[test]
fn test_simple_hole() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    13,
    0,
    vec![
      token("hello", 1, 1, 0, 5)?,
      token("hole", 2, 1, 6, 10)?,
      token("fun", 1, 1, 11, 13)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["hello", "hole", "fun"],
    Some(&[0, 6, 11]),
    Some(&[5, 10, 13]),
    None,
    Some(&[1, 2, 1]),
    Some(&[1, 1, 1]),
    Some(13),
    None,
    None,
    true,
    None,
    None,
  )
}

// Removing "of" from "wizard of oz" leaves a hole on the original path. The parallel token "woz"
// must still span all three positions.
#[test]
fn test_hole_under_syn() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    12,
    0,
    vec![
      token("wizard", 1, 1, 0, 6)?,
      token("woz", 0, 3, 0, 12)?,
      token("oz", 2, 1, 10, 12)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["wizard", "woz", "oz"],
    Some(&[0, 0, 10]),
    Some(&[6, 12, 12]),
    None,
    Some(&[1, 0, 2]),
    Some(&[1, 3, 1]),
    Some(12),
    None,
    None,
    true,
    None,
    None,
  )
}

// Both alternatives jump to node three. The intervening node numbers are unused, so "flies"
// immediately follows the alternatives.
#[test]
fn test_strangely_numbered_nodes() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    27,
    0,
    vec![
      token("dog", 1, 3, 0, 5)?,
      token("puppy", 0, 3, 0, 5)?,
      token("flies", 3, 1, 6, 11)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["dog", "puppy", "flies"],
    Some(&[0, 0, 6]),
    Some(&[5, 5, 11]),
    None,
    Some(&[1, 0, 1]),
    Some(&[1, 1, 1]),
    Some(27),
    None,
    None,
    true,
    None,
    None,
  )
}

// The six successive "a" tokens and six successive "b" tokens form separate input paths. Each
// output position should contain one of each.
#[test]
fn test_two_long_parallel_paths() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    11,
    0,
    vec![
      token("a", 1, 1, 0, 1)?,
      token("b", 0, 2, 0, 1)?,
      token("a", 1, 2, 2, 3)?,
      token("b", 1, 2, 2, 3)?,
      token("a", 1, 2, 4, 5)?,
      token("b", 1, 2, 4, 5)?,
      token("a", 1, 2, 6, 7)?,
      token("b", 1, 2, 6, 7)?,
      token("a", 1, 2, 8, 9)?,
      token("b", 1, 2, 8, 9)?,
      token("a", 1, 2, 10, 11)?,
      token("b", 1, 2, 10, 11)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["a", "b", "a", "b", "a", "b", "a", "b", "a", "b", "a", "b"],
    Some(&[0, 0, 2, 2, 4, 4, 6, 6, 8, 8, 10, 10]),
    Some(&[1, 1, 3, 3, 5, 5, 7, 7, 9, 9, 11, 11]),
    None,
    Some(&[1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0]),
    Some(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]),
    Some(11),
    None,
    None,
    true,
    None,
    None,
  )
}

// No edge reaches the start of "b". Recover the missing first step so "b" and "c" still occupy
// the last two positions spanned by "abc".
#[test]
fn test_alt_path_first_step_hole() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    3,
    0,
    vec![
      token("abc", 1, 3, 0, 3)?,
      token("b", 1, 1, 1, 2)?,
      token("c", 1, 1, 2, 3)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abc", "b", "c"],
    Some(&[0, 1, 2]),
    Some(&[3, 2, 3]),
    None,
    Some(&[1, 1, 1]),
    Some(&[3, 1, 1]),
    Some(3),
    None,
    None,
    true,
    None,
    None,
  )
}

// The following "d" fixes the end of "abc" even though the shorter edges stop at "b".
#[test]
fn test_alt_path_last_step_hole() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    4,
    0,
    vec![
      token("abc", 1, 3, 0, 3)?,
      token("a", 0, 1, 0, 1)?,
      token("b", 1, 1, 1, 2)?,
      token("d", 2, 1, 3, 4)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abc", "a", "b", "d"],
    Some(&[0, 0, 1, 3]),
    Some(&[1, 1, 2, 4]),
    None,
    Some(&[1, 0, 1, 2]),
    Some(&[3, 1, 1, 1]),
    Some(4),
    None,
    None,
    true,
    None,
    None,
  )
}

// The input increment of five becomes two. Consecutive missing positions leave one gap between
// the surviving terms.
#[test]
fn test_long_hole() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    28,
    0,
    vec![
      token("hello", 1, 1, 0, 5)?,
      token("hole", 5, 1, 20, 24)?,
      token("fun", 1, 1, 25, 28)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["hello", "hole", "fun"],
    Some(&[0, 20, 25]),
    Some(&[5, 24, 28]),
    None,
    Some(&[1, 2, 1]),
    Some(&[1, 1, 1]),
    Some(28),
    None,
    None,
    true,
    None,
    None,
  )
}

// The shorter path ends after "a". Its missing steps collapse into one gap before "d".
#[test]
fn test_alt_path_last_step_long_hole() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    4,
    0,
    vec![
      token("abc", 1, 3, 0, 3)?,
      token("a", 0, 1, 0, 1)?,
      token("d", 3, 1, 3, 4)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abc", "a", "d"],
    Some(&[0, 0, 3]),
    Some(&[1, 1, 4]),
    None,
    Some(&[1, 0, 2]),
    Some(&[2, 1, 1]),
    Some(4),
    None,
    None,
    true,
    None,
    None,
  )
}

// LUCENE-8723. No following token fixes the destination of the long edge. At end of input all
// three buffered tokens must still be released.
#[test]
fn test_alt_path_last_step_hole_without_end_token() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    2,
    0,
    vec![
      token("abc", 1, 3, 0, 3)?,
      token("a", 0, 1, 0, 1)?,
      token("b", 1, 1, 1, 2)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abc", "a", "b"],
    Some(&[0, 0, 1]),
    Some(&[1, 1, 2]),
    None,
    Some(&[1, 0, 1]),
    Some(&[1, 1, 1]),
    Some(2),
    None,
    None,
    true,
    None,
    None,
  )
}

// The next token starts beyond the end of the long edge. Recover the gap without losing the final
// token.
#[test]
fn test_alt_path_last_step_hole_followed_by_hole() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    5,
    0,
    vec![
      token("abc", 1, 3, 0, 3)?,
      token("b", 1, 1, 1, 2)?,
      token("e", 3, 1, 4, 5)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abc", "b", "e"],
    Some(&[0, 1, 4]),
    Some(&[3, 2, 5]),
    None,
    Some(&[1, 1, 2]),
    Some(&[1, 1, 1]),
    Some(5),
    None,
    None,
    true,
    None,
    None,
  )
}

// The overlapping shingles "abc" and "cde" reorder the shorter edges. Check the adjusted offsets
// when "d" moves ahead of "b".
#[test]
fn test_shingled_gap() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    5,
    0,
    vec![
      token("abc", 1, 3, 0, 3)?,
      token("a", 0, 1, 0, 1)?,
      token("b", 1, 1, 1, 2)?,
      token("cde", 1, 3, 2, 5)?,
      token("d", 1, 1, 3, 4)?,
      token("e", 1, 1, 4, 5)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abc", "a", "d", "b", "cde", "e"],
    Some(&[0, 0, 3, 3, 4, 4]),
    Some(&[1, 1, 3, 3, 5, 5]),
    None,
    Some(&[1, 0, 1, 0, 1, 0]),
    Some(&[1, 1, 1, 1, 1, 1]),
    Some(5),
    None,
    None,
    true,
    None,
    None,
  )
}

// Input positions can be released out of order. Retain the earlier buffered "b" until the later
// "d" has been emitted.
#[test]
fn test_shingled_gap_with_holes() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    5,
    0,
    vec![
      token("abc", 1, 3, 0, 3)?,
      token("b", 1, 1, 1, 2)?,
      token("cde", 1, 3, 2, 5)?,
      token("d", 1, 1, 3, 4)?,
      token("e", 1, 1, 4, 5)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abc", "d", "b", "cde", "e"],
    Some(&[0, 3, 3, 4, 4]),
    Some(&[3, 3, 3, 5, 5]),
    None,
    Some(&[1, 1, 0, 1, 0]),
    Some(&[1, 1, 1, 1, 1]),
    Some(5),
    None,
    None,
    true,
    None,
    None,
  )
}

// A leading hole contributes to the first increment even though no earlier token supplied an
// offset.
#[test]
fn test_first_token_hole() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(9, 0, vec![token("start", 2, 1, 0, 5)?]);
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["start"],
    Some(&[0]),
    Some(&[5]),
    None,
    Some(&[2]),
    Some(&[1]),
    Some(9),
    None,
    None,
    true,
    None,
    None,
  )
}

// The shingle "cd" starts after a gap. The flattened stream moves it behind "d", which now spans
// two positions.
#[test]
fn test_shingle_from_gap() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    9,
    0,
    vec![
      token("a", 1, 1, 4, 8)?,
      token("abc", 0, 3, 4, 7)?,
      token("cd", 2, 2, 6, 8)?,
      token("d", 1, 1, 7, 8)?,
      token("e", 1, 1, 8, 9)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["a", "abc", "d", "cd", "e"],
    Some(&[4, 4, 7, 7, 8]),
    Some(&[7, 7, 8, 8, 9]),
    None,
    Some(&[1, 0, 1, 1, 1]),
    Some(&[1, 1, 2, 1, 1]),
    Some(9),
    None,
    None,
    true,
    None,
    None,
  )
}

// The "cd" edge begins after a gap and shares its destination with "abcd".
#[test]
fn test_shingled_gap_alt_path() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    4,
    0,
    vec![
      token("abc", 1, 3, 0, 3)?,
      token("abcd", 0, 4, 0, 4)?,
      token("cd", 2, 2, 2, 4)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abc", "abcd", "cd"],
    Some(&[0, 0, 2]),
    Some(&[3, 4, 4]),
    None,
    Some(&[1, 0, 1]),
    Some(&[1, 2, 1]),
    Some(4),
    None,
    None,
    true,
    None,
    None,
  )
}

// The "c" edge between "ab" and "def" is missing. Several overlapping paths still connect the
// surrounding nodes.
#[test]
fn test_heavily_connected_graph_with_gap() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    7,
    0,
    vec![
      token("a", 1, 1, 0, 1)?,
      token("ab", 0, 2, 0, 2)?,
      token("abcdef", 0, 6, 0, 6)?,
      token("abcd", 0, 4, 0, 4)?,
      token("bcdef", 1, 5, 1, 7)?,
      token("def", 2, 3, 4, 7)?,
      token("e", 1, 1, 5, 6)?,
      token("f", 1, 1, 6, 7)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["a", "ab", "abcdef", "abcd", "bcdef", "e", "def", "f"],
    Some(&[0, 0, 0, 0, 5, 5, 6, 6]),
    Some(&[1, 1, 7, 1, 7, 6, 7, 7]),
    None,
    Some(&[1, 0, 0, 0, 1, 0, 1, 0]),
    Some(&[1, 1, 3, 1, 2, 1, 1, 1]),
    Some(7),
    None,
    None,
    true,
    None,
    None,
  )
}

// The disconnected start of "ef" maps to the same output position as "f", which is emitted first.
#[test]
fn test_shingle_with_large_leading_gap() -> Result<()> {
  let input = CannedTokenStream::with_offset_pos_inc(
    6,
    0,
    vec![
      token("abcde", 1, 5, 0, 5)?,
      token("ef", 4, 2, 4, 6)?,
      token("f", 1, 1, 5, 6)?,
    ],
  );
  let mut out = FlattenGraphFilter::new(input);
  assert_token_stream_contents1(
    &mut out,
    &["abcde", "f", "ef"],
    Some(&[0, 5, 5]),
    Some(&[5, 6, 6]),
    None,
    Some(&[1, 1, 0]),
    Some(&[1, 1, 1]),
    Some(6),
    None,
    None,
    true,
    None,
    None,
  )
}

// Join two or three randomly chosen tokens with the separator used in synonym map keys.
fn build_multi_token_chars_ref<R: Rng + ?Sized>(
  tokens: &[&str],
  chars_ref_builder: &mut String,
  rng: &mut R,
) {
  let src_len = rng.random_range(2..=3);
  let mut src_tokens = [""; 3];
  for token in &mut src_tokens[..src_len] {
    *token = tokens[rng.random_range(0..tokens.len())];
  }
  Builder::join(&src_tokens[..src_len], chars_ref_builder);
}
// Generate synonym paths and then remove tokens on either side of the expansion before
// flattening. This exercises graphs with missing edges.
#[test]
fn test_random_graphs() -> Result<()> {
  let base_tokens = ["t1", "t2", "t3", "t4"];
  let syn_tokens = ["s1", "s2", "s3", "s4"];
  let mut map_builder = Builder::new()?;
  let mut src = String::new();
  let mut dest = String::new();
  let mut rng = random();
  // Generate 10 through 19 rules. The low bit selects a multi-token input and the next bit
  // selects a multi-token output.
  let syn_count = rng.random_range(10..20);
  for _ in 0..syn_count {
    let kind = rng.random_range(0..4);
    if kind == 1 || kind == 3 {
      build_multi_token_chars_ref(&base_tokens, &mut src, &mut rng);
    } else {
      src.push_str(base_tokens[rng.random_range(0..base_tokens.len())]);
    }
    if kind >= 2 {
      build_multi_token_chars_ref(&syn_tokens, &mut dest, &mut rng);
    } else {
      dest.push_str(syn_tokens[rng.random_range(0..syn_tokens.len())]);
    }
    map_builder.add(&src, &dest, true)?;
    src.clear();
    dest.clear();
  }
  let syn_map = Arc::new(map_builder.build()?);
  // Choose stop words from both vocabularies so a gap can appear on an original or a generated
  // path.
  let stop_word_count = rng.random_range(1..=4);
  let mut stop_words = CharArraySet::new(true);
  while stop_words.size() < stop_word_count {
    let mut index = rng.random_range(0..base_tokens.len() + syn_tokens.len());
    let mut token_array = &base_tokens;
    if index >= base_tokens.len() {
      index -= base_tokens.len();
      token_array = &syn_tokens;
    }
    stop_words.add_str(token_array[index]);
  }
  struct WithFlattenGraph {
    syn_map: Arc<SynonymMap>,
    stop_words: Arc<CharArraySet>,
    stored: AnalyzerStoredValue,
  }
  impl Analyzer for WithFlattenGraph {
    fn create_components(&self, _field_name: &str) -> Result<TokenStreamComponents> {
      let input = WhitespaceTokenizer::new()?;
      let result = SynonymGraphFilter::new(input, self.syn_map.clone(), true)?;
      let result = StopFilter::new(result, self.stop_words.clone());
      let result = FlattenGraphFilter::new(result);
      Ok(TokenStreamComponents::new(
        AnalyzerTokenStreams::Custom(Box::new(result)),
        None,
      ))
    }
    fn stored_value(&self) -> &AnalyzerStoredValue {
      &self.stored
    }
  }
  impl Closeable for WithFlattenGraph {
    fn close(&mut self) -> Result<()> {
      self.stored.close()
    }
  }
  let with_flatten_graph = WithFlattenGraph {
    syn_map,
    stop_words: Arc::new(stop_words),
    stored: AnalyzerStoredValue::new(),
  };
  let token_count = rng.random_range(20..40);
  let mut string_tokens = Vec::with_capacity(token_count);
  while string_tokens.len() < token_count {
    string_tokens.push(base_tokens[rng.random_range(0..base_tokens.len())]);
  }
  let text = string_tokens.join(" ");
  // Flattening can change offsets. Check the resulting automaton for dead states without
  // requiring offset equality.
  let tsta = TokenStreamToAutomaton::new();
  let mut flattened_token_stream =
    with_flatten_graph.token_stream_from_text("field", text.as_str().into())?;
  assert!(!Operations::has_dead_states(
    &tsta.to_automaton(&mut *flattened_token_stream)?
  )?);
  flattened_token_stream.close()
}

// Convert a union of strings to a token graph, flatten it and convert it back. Flattening may add
// paths, but every original string must still be accepted.
#[test]
fn test_paths_not_lost() -> Result<()> {
  let mut rng = random();
  let word_count = rng.random_range(5..10);
  let mut accept_strings = Vec::with_capacity(word_count);
  for _ in 0..word_count {
    let word_len = rng.random_range(5..10);
    let mut bytes = vec![0; word_len];
    for b in &mut bytes {
      *b = rng.random_range(0..5) + 65;
    }
    accept_strings.push(BytesRef::from_bytes(bytes));
  }
  accept_strings.sort();
  accept_strings.truncate(word_count);
  let non_flattened_automaton = Automata::make_string_union(&accept_strings)?;
  let ts = AutomatonToTokenStream::to_token_stream(&non_flattened_automaton)?;
  let mut flattened_token_stream = FlattenGraphFilter::new(ts);
  let tsta = TokenStreamToAutomaton::new();
  let flattened_automaton = tsta.to_automaton(&mut flattened_token_stream)?;
  // Each input byte became a separate token. Match the position separators inserted during
  // conversion back to an automaton.
  let accept_strings_with_pos_sep = create_accept_strings_with_pos_sep(&accept_strings);
  for accept_string in &accept_strings_with_pos_sep {
    assert!(
      recursively_validate(accept_string, 0, 0, &flattened_automaton),
      "string not accepted {}",
      accept_string.utf8_to_string()?
    );
  }
  Ok(())
}
// Insert a position separator between adjacent bytes, leaving both ends unpadded.
fn create_accept_strings_with_pos_sep(
  accept_strings: &[BytesRef<Vec<u8>>],
) -> Vec<BytesRef<Vec<u8>>> {
  let mut accept_strings_with_pos_sep = Vec::with_capacity(accept_strings.len());
  for accept_string in accept_strings {
    let mut with_pos_sep = vec![0; accept_string.length * 2 - 1];
    for (i, &value) in accept_string.as_byte_slice().iter().enumerate() {
      with_pos_sep[i * 2] = value;
      if i * 2 + 1 < with_pos_sep.len() {
        with_pos_sep[i * 2 + 1] = POS_SEP as u8;
      }
    }
    accept_strings_with_pos_sep.push(BytesRef::from_bytes(with_pos_sep));
  }
  accept_strings_with_pos_sep
}
// Test acceptance directly on a potentially nondeterministic automaton. A path succeeds only
// after consuming the entire string in an accepting state.
fn recursively_validate(
  accept_string: &BytesRef<Vec<u8>>,
  accept_string_index: usize,
  state: i32,
  automaton: &Automaton,
) -> bool {
  if accept_string_index == accept_string.length {
    return automaton.is_accept(state);
  }
  let mut transition = Transition::default();
  automaton.init_transition(state, &mut transition);
  let num_transitions = automaton.get_num_transitions_with_state(state);
  let mut accept = false;
  // Several transitions can match the same label. Try each destination until a suffix succeeds.
  for i in 0..num_transitions {
    automaton.get_transition(state, i, &mut transition);
    let label = i32::from(accept_string.as_byte_slice()[accept_string_index]);
    if transition.min <= label && transition.max >= label {
      accept = recursively_validate(
        accept_string,
        accept_string_index + 1,
        transition.dest,
        automaton,
      );
    }
    if accept {
      break;
    }
  }
  accept
}
